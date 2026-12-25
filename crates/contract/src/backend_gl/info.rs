//! GL の adapter の情報を読む子モジュール（TASK-2604 のポインタ）。
//!
//! `GL_RENDERER`・`GL_VENDOR`・`GL_VERSION` から、名前・ベンダーの番号・種別・driver の詳細を決める。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use std::ffi::CStr;

use fandhe_silicon_core::adapter::{AdapterInfo, DeviceType, InfoValue};
use fandhe_silicon_core::capability::BackendKind;

use super::gl::{Current, StringName};

/// 小文字の `GL_VENDOR` に含まれる語と、ベンダーの番号。上から順に照らす。
///
/// 番号は PCI のベンダーの番号。Mesa は PCI の番号を持たないので、Vulkan の `VK_VENDOR_ID_MESA`。
const VENDORS: [(&str, u32); 9] = [
    ("amd", 0x1002),
    ("imgtec", 0x1010),
    ("nvidia", 0x10DE),
    ("arm", 0x13B5),
    ("qualcomm", 0x5143),
    ("intel", 0x8086),
    ("broadcom", 0x14E4),
    ("mesa", 0x1_0005),
    ("apple", 0x106B),
];

/// `GL_VENDOR` に含まれれば統合 GPU と答える語。
const INTEGRATED_VENDORS: [&str; 2] = ["qualcomm", "intel"];

/// `GL_RENDERER` に含まれれば統合 GPU と答える語。先頭の空白も語の一部。
const INTEGRATED: [&str; 24] = [
    " xpress",
    "amd renoir",
    "radeon hd 4200",
    "radeon hd 4250",
    "radeon hd 4290",
    "radeon hd 4270",
    "radeon hd 4225",
    "radeon hd 3100",
    "radeon hd 3200",
    "radeon hd 3000",
    "radeon hd 3300",
    "radeon(tm) r4 graphics",
    "radeon(tm) r5 graphics",
    "radeon(tm) r6 graphics",
    "radeon(tm) r7 graphics",
    "radeon r7 graphics",
    "nforce",
    "tegra",
    "shield",
    "igp",
    "mali",
    "intel",
    "v3d",
    "apple m",
];

/// `GL_RENDERER` に含まれれば CPU の実装と答える語。
const SOFTWARE: [&str; 3] = ["mesa offscreen", "swiftshader", "llvmpipe"];

/// 隠されていない `GL_VENDOR` と `GL_RENDERER` を読める拡張。WebGL の拡張なので、WebGL でない GL の一覧には普通は載らず、
/// そのときは `GL_VENDOR` と `GL_RENDERER` をそのまま読む。
const UNMASKED: &str = "WEBGL_debug_renderer_info";

/// adapter の情報を読む。読めない文字列は、その欄だけを `ReadFailed` にする。
pub(super) fn read(gl: &Current<'_>) -> AdapterInfo {
    let (renderer_name, vendor_name) = names(gl);
    let renderer = gl.raw_string(renderer_name);
    let vendor = gl.raw_string(vendor_name);
    let version = gl.raw_string(StringName::Version);
    let vendor_words = lowercase(vendor.as_deref());

    let device_type = device_type(&vendor_words, &lowercase(renderer.as_deref()));
    let mut info = AdapterInfo::new(BackendKind::Gl, device_type);
    info.name = text(renderer_name, renderer.as_deref());
    info.vendor = match vendor {
        Some(_) => InfoValue::Known(vendor_number(&vendor_words)),
        None => null(vendor_name),
    };
    info.driver_info = text(StringName::Version, version.as_deref());
    info
}

/// 名前とベンダーを読む問い合わせ。ふつうは `GL_RENDERER` と `GL_VENDOR`。拡張の一覧に `UNMASKED` の名前がそのまま
/// 在るときだけ、隠されていない方を選ぶ。
fn names(gl: &Current<'_>) -> (StringName, StringName) {
    let extensions = gl.extensions().unwrap_or_default();
    if extensions.iter().any(|name| name == UNMASKED) {
        (StringName::UnmaskedRenderer, StringName::UnmaskedVendor)
    } else {
        (StringName::Renderer, StringName::Vendor)
    }
}

/// 語を探すための小文字の写し。UTF-8 でない並びは置き換え、null は空にする。
fn lowercase(text: Option<&CStr>) -> String {
    text.map(|text| text.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// 小文字の `GL_VENDOR` からベンダーの番号を決める。どの語も含まなければ 0。
fn vendor_number(vendor: &str) -> u32 {
    let found = VENDORS.iter().find(|(word, _)| vendor.contains(word));
    found.map_or(0, |(_, number)| *number)
}

/// 小文字の `GL_VENDOR` と `GL_RENDERER` から種別を決める。統合 GPU の語を CPU の語より先に見る。
///
/// `DiscreteGpu` は返さない。
fn device_type(vendor: &str, renderer: &str) -> DeviceType {
    let contains = |text: &str, words: &[&str]| words.iter().any(|word| text.contains(word));
    if contains(vendor, &INTEGRATED_VENDORS) || contains(renderer, &INTEGRATED) {
        DeviceType::IntegratedGpu
    } else if contains(renderer, &SOFTWARE) {
        DeviceType::Cpu
    } else {
        DeviceType::Other
    }
}

/// `name` の文字列をそのまま値にする。UTF-8 でない並びは、置き換えずに失敗とする。
fn text(name: StringName, text: Option<&CStr>) -> InfoValue<String> {
    match text.map(CStr::to_str) {
        Some(Ok(text)) => InfoValue::Known(text.to_owned()),
        Some(Err(_)) => failed(name, "is not UTF-8"),
        None => null(name),
    }
}

/// `name` に null が返ったときの値。
fn null<T>(name: StringName) -> InfoValue<T> {
    failed(name, "is null")
}

/// `name` を読めなかったときの値。読んだ文字列は載せない。
fn failed<T>(name: StringName, reason: &str) -> InfoValue<T> {
    InfoValue::ReadFailed {
        op: "glGetString",
        detail: format!("{name:?} {reason}"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::checks::{Row, assert_calls};
    use super::super::simulation::{Call, GlCall, NoContext, Simulation, When};
    use super::super::values::{GlValues, SAMPLE};
    use super::*;

    const GET_STRING: Call = Call::Gl(GlCall::GetString);
    const GET_INTEGER: Call = Call::Gl(GlCall::GetIntegerv);
    const GET_EXTENSION: Call = Call::Gl(GlCall::GetStringi);

    fn read_with(simulation: &Simulation, values: GlValues) -> AdapterInfo {
        read(&Current::simulated(
            simulation,
            &values,
            Box::new(NoContext),
        ))
    }

    fn info_of(vendor: &'static str, renderer: &'static str) -> AdapterInfo {
        let values = GlValues {
            vendor: Some(vendor),
            renderer: Some(renderer),
            ..SAMPLE.gl
        };
        read_with(&Simulation::new(), values)
    }

    fn read_failed<T>(detail: &str) -> InfoValue<T> {
        InfoValue::ReadFailed {
            op: "glGetString",
            detail: detail.to_owned(),
        }
    }

    // GL-49
    #[test]
    fn the_name_and_the_driver_info_are_the_strings_as_they_are() {
        let simulation = Simulation::new();
        let values = GlValues {
            vendor: Some("NVIDIA Corporation"),
            renderer: Some("Simulated Renderer/PCIe/SSE2"),
            version: Some("4.6.0 Simulated 1.2"),
            extensions: &["GL_WEBGL_debug_renderer_info"],
            ..SAMPLE.gl
        };
        let mut expected = AdapterInfo::new(BackendKind::Gl, DeviceType::Other);
        expected.name = InfoValue::Known("Simulated Renderer/PCIe/SSE2".to_owned());
        expected.vendor = InfoValue::Known(0x10DE);
        expected.driver_info = InfoValue::Known("4.6.0 Simulated 1.2".to_owned());
        assert_eq!(read_with(&simulation, values), expected);
        assert_calls(
            &simulation.log(),
            &[
                Row::passes(GET_INTEGER, "0x821D"),
                Row::passes(GET_EXTENSION, "0"),
                Row::passes(GET_STRING, "Renderer"),
                Row::passes(GET_STRING, "Vendor"),
                Row::passes(GET_STRING, "Version"),
            ],
        );
    }

    // GL-49
    #[test]
    fn the_unmasked_strings_are_used_only_with_the_extension() {
        let values = GlValues {
            vendor: Some("Masked"),
            renderer: Some("Masked Renderer"),
            unmasked_vendor: Some("Intel"),
            unmasked_renderer: Some("Intel(R) UHD Graphics"),
            ..SAMPLE.gl
        };
        let listed = GlValues {
            extensions: &["GL_ARB_compute_shader", "WEBGL_debug_renderer_info"],
            ..values
        };
        let mut masked = AdapterInfo::new(BackendKind::Gl, DeviceType::Other);
        masked.name = InfoValue::Known("Masked Renderer".to_owned());
        masked.vendor = InfoValue::Known(0);
        masked.driver_info = InfoValue::Known("4.6.0 Simulated".to_owned());
        let mut unmasked = AdapterInfo::new(BackendKind::Gl, DeviceType::IntegratedGpu);
        unmasked.name = InfoValue::Known("Intel(R) UHD Graphics".to_owned());
        unmasked.vendor = InfoValue::Known(0x8086);
        unmasked.driver_info = masked.driver_info.clone();
        assert_eq!(read_with(&Simulation::new(), values), masked);
        assert_eq!(read_with(&Simulation::new(), listed), unmasked);

        // 拡張の一覧を読めなければ、隠されうる方を使う。
        let unreadable = Simulation::new().failing(GET_EXTENSION, When::Nth(1), 0x0502);
        assert_eq!(read_with(&unreadable, listed), masked);

        // 隠されていない方を読めなくても、隠されうる方には戻らない。
        let null = GlValues {
            unmasked_vendor: None,
            unmasked_renderer: None,
            ..listed
        };
        let info = read_with(&Simulation::new(), null);
        assert_eq!(info.name, read_failed("UnmaskedRenderer is null"));
        assert_eq!(info.vendor, read_failed("UnmaskedVendor is null"));
        assert_eq!(info.device_type, DeviceType::Other);
    }

    // GL-50
    #[test]
    fn the_vendor_number_follows_the_first_word_in_the_table_order() {
        for (vendor, number) in [
            ("AMD", 0x1002),
            ("imgtec", 0x1010),
            ("NVIDIA Corporation", 0x10DE),
            ("ARM", 0x13B5),
            ("Qualcomm", 0x5143),
            ("Intel Open Source Technology Center", 0x8086),
            ("Broadcom", 0x14E4),
            ("Mesa", 0x1_0005),
            ("Apple", 0x106B),
            // 2 つの語を含むとき。文字列の中の順ではなく、表の順で決まる。
            ("imgtec amd", 0x1002),
            ("nvidia imgtec", 0x1010),
            ("arm nvidia", 0x10DE),
            ("qualcomm arm", 0x13B5),
            ("intel qualcomm", 0x5143),
            ("broadcom intel", 0x8086),
            ("mesa broadcom", 0x14E4),
            ("apple mesa", 0x1_0005),
            // どの語も含まない。
            ("", 0),
            ("Simulated", 0),
            ("ATI Technologies Inc.", 0),
        ] {
            let info = info_of(vendor, "Simulated Renderer");
            assert_eq!(info.vendor, InfoValue::Known(number), "{vendor:?}");
        }
    }

    // GL-51・GL-52・GL-53
    #[test]
    fn the_device_type_follows_the_words_of_the_renderer() {
        use DeviceType::{Cpu, IntegratedGpu, Other};
        for (renderer, device_type) in [
            ("Radeon Xpress Series", IntegratedGpu),
            ("AMD RENOIR (DRM 3.42.0)", IntegratedGpu),
            ("ATI Radeon HD 4200", IntegratedGpu),
            ("ATI Radeon HD 4250", IntegratedGpu),
            ("ATI Radeon HD 4290", IntegratedGpu),
            ("ATI Radeon HD 4270", IntegratedGpu),
            ("ATI Radeon HD 4225", IntegratedGpu),
            ("ATI Radeon HD 3100", IntegratedGpu),
            ("ATI Radeon HD 3200", IntegratedGpu),
            ("ATI Radeon HD 3000", IntegratedGpu),
            ("ATI Radeon HD 3300", IntegratedGpu),
            ("AMD Radeon(TM) R4 Graphics", IntegratedGpu),
            ("AMD Radeon(TM) R5 Graphics", IntegratedGpu),
            ("AMD Radeon(TM) R6 Graphics", IntegratedGpu),
            ("AMD Radeon(TM) R7 Graphics", IntegratedGpu),
            ("AMD Radeon R7 Graphics", IntegratedGpu),
            ("nForce", IntegratedGpu),
            ("NVIDIA Tegra", IntegratedGpu),
            ("SHIELD", IntegratedGpu),
            ("RS880 IGP", IntegratedGpu),
            ("Mali-G78", IntegratedGpu),
            ("Mesa Intel(R) UHD Graphics", IntegratedGpu),
            ("V3D 4.2", IntegratedGpu),
            ("Apple M1", IntegratedGpu),
            ("Mesa OffScreen", Cpu),
            ("SwiftShader Device", Cpu),
            ("llvmpipe (LLVM 17.0.6, 256 bits)", Cpu),
            // 両方の語を含めば統合 GPU。
            ("llvmpipe on intel", IntegratedGpu),
            // 語に届かない形。
            ("Xpress Series", Other),
            ("Radeon Express", Other),
            ("Radeon RX Renoir", Other),
            ("ATI Radeon HD 4870", Other),
            ("AMD Radeon(TM) R9 Graphics", Other),
            ("AMD Radeon(TM) R7 200", Other),
            ("AMD Radeon R5 Graphics", Other),
            ("Apple GPU", Other),
            ("Mesa DRI", Other),
            ("NVIDIA GeForce RTX 4090/PCIe/SSE2", Other),
            ("", Other),
        ] {
            let info = info_of("Simulated", renderer);
            assert_eq!(info.device_type, device_type, "{renderer:?}");
            assert_eq!(info.name, InfoValue::Known(renderer.to_owned()));
        }
    }

    // GL-51・GL-53
    #[test]
    fn two_vendors_are_integrated_whatever_the_renderer_is() {
        for (vendor, device_type) in [
            ("Qualcomm", DeviceType::IntegratedGpu),
            ("Intel", DeviceType::IntegratedGpu),
            ("ARM", DeviceType::Cpu),
            ("Mesa", DeviceType::Cpu),
        ] {
            let info = info_of(vendor, "llvmpipe");
            assert_eq!(info.device_type, device_type, "{vendor:?}");
        }
        for vendor in ["AMD", "NVIDIA Corporation", "Broadcom", "Apple"] {
            let info = info_of(vendor, "Simulated Renderer");
            assert_eq!(info.device_type, DeviceType::Other, "{vendor:?}");
        }
    }

    #[test]
    fn a_null_string_fails_only_its_own_field() {
        let strings = GlValues {
            vendor: Some("Intel"),
            renderer: Some("llvmpipe"),
            ..SAMPLE.gl
        };
        let full = read_with(&Simulation::new(), strings);
        for (nth, change) in [
            (
                1,
                (|info| info.name = read_failed("Renderer is null")) as fn(&mut AdapterInfo),
            ),
            (2, |info| {
                info.vendor = read_failed("Vendor is null");
                // ベンダーが無ければ、残りの文字列で決まる。
                info.device_type = DeviceType::Cpu;
            }),
            (3, |info| {
                info.driver_info = read_failed("Version is null");
            }),
        ] {
            let simulation = Simulation::new().failing(GET_STRING, When::Nth(nth), 0x0502);
            let mut expected = full.clone();
            change(&mut expected);
            assert_eq!(read_with(&simulation, strings), expected, "{nth}");
            assert_eq!(simulation.unused_failures(), []);
        }
    }

    #[test]
    fn bytes_that_are_not_utf8_are_not_replaced_in_a_value() {
        assert_eq!(
            text(StringName::Renderer, Some(c"r\xFFr")),
            read_failed("Renderer is not UTF-8")
        );
        // 語は、読める部分で探す。
        assert_eq!(lowercase(Some(c"\xFF Intel")), "\u{FFFD} intel");
    }
}
