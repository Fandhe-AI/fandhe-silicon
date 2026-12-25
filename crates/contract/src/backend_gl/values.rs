//! 模擬が返す GL・EGL・WGL の値の表。試験のビルドにだけ在る。
//!
//! 作った値の表と、ドライバーが返した値を書き取った表は同じ型で、出どころ（`Source`）で見分ける。
//! 欄は全部 `'static` なので、`..` で一部の欄だけを替えた表を定数として並べられる。

#![forbid(unsafe_code)]

use super::gl::{IntegerName, StringName};

/// 表の値の出どころ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    /// 試験のために作った値。
    Simulated,
    /// ドライバーが返した値を書き取ったもの。中は、どの記録から写したかの短い名前。
    Recorded(&'static str),
}

/// 1 つのドライバーの値の表。
#[derive(Debug, Clone, Copy)]
pub(super) struct Values {
    /// 表の名前。
    pub(super) name: &'static str,
    /// 値の出どころ。
    pub(super) source: Source,
    /// EGL の値。EGL を使わない表では `None`。
    pub(super) egl: Option<EglValues>,
    /// WGL の値。WGL を使わない表では `None`。
    pub(super) wgl: Option<WglValues>,
    /// GL の値。
    pub(super) gl: GlValues,
}

/// EGL の値。文字列は EGL が返す形のまま（拡張は空白区切り）。null は `None`。
#[derive(Debug, Clone, Copy)]
pub(super) struct EglValues {
    /// `eglInitialize` が返す版（major・minor）。
    pub(super) version: (i32, i32),
    /// display の `EGL_VENDOR`。
    pub(super) vendor: Option<&'static str>,
    /// display なしの `EGL_EXTENSIONS`。
    pub(super) client_extensions: Option<&'static str>,
    /// display の `EGL_EXTENSIONS`。
    pub(super) display_extensions: Option<&'static str>,
    /// display の `EGL_CLIENT_APIS`。
    pub(super) client_apis: Option<&'static str>,
}

/// WGL の値。
#[derive(Debug, Clone, Copy)]
pub(super) struct WglValues {
    /// `wglGetExtensionsStringARB` の値（空白区切り）。null は `None`。
    pub(super) extensions: Option<&'static str>,
}

/// GL の値。null の文字列は `None`。
#[derive(Debug, Clone, Copy)]
pub(super) struct GlValues {
    /// `GL_VENDOR`。
    pub(super) vendor: Option<&'static str>,
    /// `GL_RENDERER`。
    pub(super) renderer: Option<&'static str>,
    /// `GL_VERSION`。
    pub(super) version: Option<&'static str>,
    /// `GL_SHADING_LANGUAGE_VERSION`。
    pub(super) shading_language_version: Option<&'static str>,
    /// `UNMASKED_VENDOR_WEBGL`。
    pub(super) unmasked_vendor: Option<&'static str>,
    /// `UNMASKED_RENDERER_WEBGL`。
    pub(super) unmasked_renderer: Option<&'static str>,
    /// 拡張の名前。`GL_NUM_EXTENSIONS` はこの並びの長さになる。
    pub(super) extensions: &'static [&'static str],
    /// 整数の問い合わせの値。
    pub(super) integers: &'static [(IntegerName, i32)],
}

impl GlValues {
    /// 文字列の値。
    pub(super) fn string(&self, name: StringName) -> Option<&'static str> {
        match name {
            StringName::Vendor => self.vendor,
            StringName::Renderer => self.renderer,
            StringName::Version => self.version,
            StringName::ShadingLanguageVersion => self.shading_language_version,
            StringName::UnmaskedVendor => self.unmasked_vendor,
            StringName::UnmaskedRenderer => self.unmasked_renderer,
        }
    }

    /// 整数の値。表に無い名前は、0 と取り違えないように panic する。
    pub(super) fn integer(&self, name: IntegerName) -> i32 {
        if name == IntegerName::NUM_EXTENSIONS {
            return i32::try_from(self.extensions.len()).expect("extension count fits in i32");
        }
        let found = self.integers.iter().find(|(listed, _)| *listed == name);
        found
            .unwrap_or_else(|| panic!("{name} is not in the table"))
            .1
    }

    /// `index` 番目の拡張の名前。
    pub(super) fn extension(&self, index: u32) -> Option<&'static str> {
        self.extensions.get(usize::try_from(index).ok()?).copied()
    }
}

impl Values {
    /// 試験の出力に残す行。`gl-env: <欄>=<値>` を 1 行ずつ返す。出どころの行で、作った値と書き取った値を見分けられる。
    pub(super) fn record_lines(&self) -> Vec<String> {
        let source = match self.source {
            Source::Simulated => "simulated".to_string(),
            Source::Recorded(label) => format!("recorded:{label}"),
        };
        let mut fields = vec![("table", self.name.to_string()), ("source", source)];
        if let Some(egl) = &self.egl {
            fields.push((
                "EGL_VERSION",
                format!("{}.{}", egl.version.0, egl.version.1),
            ));
            fields.push(("EGL_VENDOR", text(egl.vendor)));
            fields.push(("EGL_CLIENT_APIS", text(egl.client_apis)));
            fields.push(("EGL_CLIENT_EXTENSIONS", text(egl.client_extensions)));
            fields.push(("EGL_DISPLAY_EXTENSIONS", text(egl.display_extensions)));
        }
        if let Some(wgl) = &self.wgl {
            fields.push(("WGL_EXTENSIONS", text(wgl.extensions)));
        }
        for (field, name) in [
            ("GL_VENDOR", StringName::Vendor),
            ("GL_RENDERER", StringName::Renderer),
            ("GL_VERSION", StringName::Version),
            (
                "GL_SHADING_LANGUAGE_VERSION",
                StringName::ShadingLanguageVersion,
            ),
        ] {
            fields.push((field, text(self.gl.string(name))));
        }
        fields.push(("GL_EXTENSIONS", self.gl.extensions.join(" ")));
        let mut lines: Vec<String> = fields
            .iter()
            .map(|(field, value)| format!("gl-env: {field}={value}"))
            .collect();
        for (name, value) in self.gl.integers {
            lines.push(format!("gl-env: {name}={value}"));
        }
        lines
    }
}

/// null は `(null)` と書く。
fn text(value: Option<&str>) -> String {
    value.unwrap_or("(null)").to_string()
}

/// 試験が土台にする表。
pub(super) const SAMPLE: Values = Values {
    name: "sample",
    source: Source::Simulated,
    egl: Some(EglValues {
        version: (1, 5),
        vendor: Some("Simulated EGL"),
        client_extensions: Some("EGL_EXT_platform_base EGL_MESA_platform_surfaceless"),
        display_extensions: Some("EGL_KHR_create_context EGL_KHR_surfaceless_context"),
        client_apis: Some("OpenGL OpenGL_ES"),
    }),
    wgl: Some(WglValues {
        extensions: Some("WGL_ARB_create_context WGL_ARB_create_context_profile"),
    }),
    gl: GlValues {
        vendor: Some("Simulated"),
        renderer: Some("Simulated Renderer"),
        version: Some("4.6.0 Simulated"),
        shading_language_version: Some("4.60"),
        unmasked_vendor: None,
        unmasked_renderer: None,
        extensions: &["GL_ARB_compute_shader", "GL_ARB_draw_indirect"],
        integers: &[
            (IntegerName::MAX_TEXTURE_SIZE, 16384),
            (IntegerName::CONTEXT_PROFILE_MASK, 0x1),
            (IntegerName::MAX_SHADER_STORAGE_BLOCK_SIZE, 134_217_728),
        ],
    },
};

#[cfg(test)]
mod tests {
    use super::*;

    const VERSIONS: [Option<&str>; 4] = [Some("3.2.0"), Some("3.3.0"), Some("OpenGL ES 3.2"), None];
    const EXTENSIONS: [&[&str]; 3] = [
        &[],
        &["GL_ARB_compute_shader"],
        &["GL_ARB_compute_shader", "GL_ARB_draw_indirect"],
    ];

    #[test]
    fn every_combination_of_version_and_extensions_is_returned() {
        for version in VERSIONS {
            for extensions in EXTENSIONS {
                let values = GlValues {
                    version,
                    extensions,
                    ..SAMPLE.gl
                };
                assert_eq!(values.string(StringName::Version), version);
                assert_eq!(values.string(StringName::Vendor), Some("Simulated"));
                let count = values.integer(IntegerName::NUM_EXTENSIONS);
                assert_eq!(usize::try_from(count), Ok(extensions.len()));
                for (index, name) in (0..).zip(extensions) {
                    assert_eq!(values.extension(index), Some(*name));
                }
                assert_eq!(values.extension(u32::try_from(count).unwrap()), None);
            }
        }
    }

    #[test]
    #[should_panic(expected = "is not in the table")]
    fn an_unlisted_integer_is_not_zero() {
        let values = GlValues {
            integers: &[],
            ..SAMPLE.gl
        };
        let _ = values.integer(IntegerName::MAX_TEXTURE_SIZE);
    }

    #[test]
    fn record_lines_tell_the_source() {
        let recorded = Values {
            name: "driver",
            source: Source::Recorded("example"),
            egl: None,
            wgl: None,
            gl: GlValues {
                vendor: None,
                ..SAMPLE.gl
            },
        };
        assert_eq!(
            SAMPLE.record_lines(),
            [
                "gl-env: table=sample",
                "gl-env: source=simulated",
                "gl-env: EGL_VERSION=1.5",
                "gl-env: EGL_VENDOR=Simulated EGL",
                "gl-env: EGL_CLIENT_APIS=OpenGL OpenGL_ES",
                "gl-env: EGL_CLIENT_EXTENSIONS=EGL_EXT_platform_base EGL_MESA_platform_surfaceless",
                "gl-env: EGL_DISPLAY_EXTENSIONS=EGL_KHR_create_context EGL_KHR_surfaceless_context",
                "gl-env: WGL_EXTENSIONS=WGL_ARB_create_context WGL_ARB_create_context_profile",
                "gl-env: GL_VENDOR=Simulated",
                "gl-env: GL_RENDERER=Simulated Renderer",
                "gl-env: GL_VERSION=4.6.0 Simulated",
                "gl-env: GL_SHADING_LANGUAGE_VERSION=4.60",
                "gl-env: GL_EXTENSIONS=GL_ARB_compute_shader GL_ARB_draw_indirect",
                "gl-env: 0x0D33=16384",
                "gl-env: 0x9126=1",
                "gl-env: 0x90DE=134217728",
            ]
        );
        assert_eq!(
            recorded.record_lines()[..3],
            [
                "gl-env: table=driver",
                "gl-env: source=recorded:example",
                "gl-env: GL_VENDOR=(null)",
            ]
        );
    }
}
