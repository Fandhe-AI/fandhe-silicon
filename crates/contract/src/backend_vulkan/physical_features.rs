//! 物理 device の拡張の一覧と `vkGetPhysicalDeviceFeatures2` の鎖の読み。
//!
//! 下位の呼び出しは、拡張の一覧の取得 1 か所と、機能の構造体の鎖の読み 1 か所だけにまとめる。
//! 呼び出し側（timeline semaphore の門・`shader_arith`・ASTC の HDR・64 ビット整数の image atomic・ycbcr 変換・画像の範囲外のアクセスの守りの捕捉・描画の device の要件の照らし）は、読む範囲を渡して結果の値だけを受ける。

use std::ffi::CStr;

use ash::vk;

use fandhe_silicon_core::error::ContractError;

use super::{
    api_version_at_least_1_1, api_version_at_least_1_3, effective_api_version, vk_failure,
};

/// 版が 1.2 以上か。variant が 0 以外は偽。
#[cfg(any(feature = "fault-injection", feature = "vulkan-shader-arith"))]
pub(super) fn api_version_at_least_1_2(v: u32) -> bool {
    let (variant, major, minor, _) = super::version_parts(v);
    variant == 0 && (major, minor) >= (1, 2)
}

/// 拡張の一覧に `name` があるか。名前は完全一致で比べ、NUL で終わらない名前の項目は無いものとして扱う。
pub(super) fn has_extension(props: &[vk::ExtensionProperties], name: &CStr) -> bool {
    props
        .iter()
        .any(|p| p.extension_name_as_c_str().is_ok_and(|n| n == name))
}

/// 物理 device の拡張の一覧を取る。実効の版が 1.1 以上の門を通した後にだけ呼ぶ。
pub(super) fn device_extensions(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
) -> Result<Vec<vk::ExtensionProperties>, vk::Result> {
    // SAFETY: `instance` は生きている instance、`physical` はその instance が列挙した物理 device。
    // 層の指定は無い（null）ので、拡張の一覧は device 全体のものを返す。呼び出し側が版の門を通した後だけ呼ぶ。
    unsafe { instance.enumerate_device_extension_properties(physical) }
}

/// 読む範囲。立てた項目の構造体だけを鎖につなぐ。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Features2Plan {
    /// `VkPhysicalDeviceTimelineSemaphoreFeatures`（実効の版が 1.2 以上のときだけ読む）。
    #[cfg(feature = "fault-injection")]
    pub(super) timeline_semaphore: bool,
    /// `VkPhysicalDeviceShaderFloat16Int8Features`（実効の版が 1.2 以上のときだけ読む）。
    #[cfg(feature = "vulkan-shader-arith")]
    pub(super) float16_int8: bool,
    /// `VkPhysicalDevice16BitStorageFeatures`（実効の版が 1.2 以上のときだけ読む）。
    #[cfg(feature = "vulkan-shader-arith")]
    pub(super) storage_16bit: bool,
    /// `VkPhysicalDeviceShaderAtomicFloatFeaturesEXT`。拡張の一覧で確かめた後にだけ立てる。
    #[cfg(feature = "vulkan-shader-arith")]
    pub(super) atomic_float: bool,
    /// `VkPhysicalDeviceTextureCompressionASTCHDRFeatures`。版が 1.3 以上、または拡張の一覧で確かめた後にだけ立てる。
    pub(super) astc_hdr: bool,
    /// `VkPhysicalDeviceShaderImageAtomicInt64FeaturesEXT`。拡張の一覧で確かめた後にだけ立てる。
    pub(super) image_int64_atomic: bool,
    /// `VkPhysicalDeviceSamplerYcbcrConversionFeatures`（1.1 core。実効の版が 1.1 以上のときだけ読む）。
    pub(super) sampler_ycbcr_conversion: bool,
    /// `VkPhysicalDeviceDynamicRenderingFeatures`（1.3 core。実効の版が 1.3 以上のときだけ読む）。
    pub(super) dynamic_rendering: bool,
    /// `VkPhysicalDeviceImageRobustnessFeatures`。版が 1.3 以上、または拡張の一覧で確かめた後にだけ立てる。
    pub(super) image_robustness: bool,
}

impl Features2Plan {
    /// ASTC の HDR の構造体だけを読む範囲。
    pub(super) fn astc_hdr_only() -> Self {
        Self {
            #[cfg(feature = "fault-injection")]
            timeline_semaphore: false,
            #[cfg(feature = "vulkan-shader-arith")]
            float16_int8: false,
            #[cfg(feature = "vulkan-shader-arith")]
            storage_16bit: false,
            #[cfg(feature = "vulkan-shader-arith")]
            atomic_float: false,
            astc_hdr: true,
            image_int64_atomic: false,
            sampler_ycbcr_conversion: false,
            dynamic_rendering: false,
            image_robustness: false,
        }
    }

    /// 64 ビット整数の image atomic の構造体だけを読む範囲。
    pub(super) fn image_int64_atomic_only() -> Self {
        Self {
            image_int64_atomic: true,
            ..Self::default()
        }
    }

    /// timeline semaphore の構造体だけを読む範囲。
    #[cfg(feature = "fault-injection")]
    pub(super) fn timeline_semaphore_only() -> Self {
        Self {
            timeline_semaphore: true,
            #[cfg(feature = "vulkan-shader-arith")]
            float16_int8: false,
            #[cfg(feature = "vulkan-shader-arith")]
            storage_16bit: false,
            #[cfg(feature = "vulkan-shader-arith")]
            atomic_float: false,
            astc_hdr: false,
            image_int64_atomic: false,
            sampler_ycbcr_conversion: false,
            dynamic_rendering: false,
            image_robustness: false,
        }
    }

    /// ycbcr 変換の機能の構造体だけを読む範囲。
    pub(super) fn sampler_ycbcr_conversion_only() -> Self {
        Self {
            sampler_ycbcr_conversion: true,
            ..Self::default()
        }
    }

    /// `dynamicRendering` の機能の構造体だけを読む範囲。
    pub(super) fn dynamic_rendering_only() -> Self {
        Self {
            dynamic_rendering: true,
            ..Self::default()
        }
    }

    /// 画像の範囲外のアクセスの守りの構造体だけを読む範囲。
    pub(super) fn image_robustness_only() -> Self {
        Self {
            image_robustness: true,
            ..Self::default()
        }
    }
}

/// 画像の範囲外のアクセスの守りの捕捉。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ImageRobustnessCapture {
    /// 守りが使えるか。版が 1.1 未満で読まなかったときは `None`。
    pub(super) supported: Option<bool>,
    /// 有効にするとき、拡張 `VK_EXT_image_robustness` の名前も有効にする（版が 1.3 未満で機能が真）。
    pub(super) needs_extension: bool,
}

/// `robustImageAccess` の捕捉。実効の版が 1.1 未満なら何も呼ばない。1.3 以上は core なので `read_feature` だけを
/// 1 回呼ぶ。その間の版は `list_extension` を 1 回呼び、拡張があるときだけ `read_feature` を 1 回呼ぶ。
/// 一覧の取得の失敗は `Err`。`open_device` から呼ばれ、下位の呼び出しは閉包が担う。
pub(super) fn capture_image_robustness(
    instance_version: u32,
    physical_version: u32,
    list_extension: impl FnOnce() -> Result<bool, vk::Result>,
    read_feature: impl FnOnce() -> bool,
) -> Result<ImageRobustnessCapture, ContractError> {
    let version = effective_api_version(instance_version, physical_version);
    if !api_version_at_least_1_1(version) {
        return Ok(ImageRobustnessCapture {
            supported: None,
            needs_extension: false,
        });
    }
    if api_version_at_least_1_3(version) {
        return Ok(ImageRobustnessCapture {
            supported: Some(read_feature()),
            needs_extension: false,
        });
    }
    let listed =
        list_extension().map_err(|e| vk_failure("enumerate_device_extension_properties", e))?;
    let supported = listed && read_feature();
    Ok(ImageRobustnessCapture {
        supported: Some(supported),
        needs_extension: supported,
    })
}

/// 読んだ値。読まなかった項目は偽。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Features2Read {
    #[cfg(feature = "fault-injection")]
    pub(super) timeline_semaphore: bool,
    #[cfg(feature = "vulkan-shader-arith")]
    pub(super) shader_float16: bool,
    #[cfg(feature = "vulkan-shader-arith")]
    pub(super) storage_buffer_16bit_access: bool,
    #[cfg(feature = "vulkan-shader-arith")]
    pub(super) shader_buffer_float32_atomic_add: bool,
    pub(super) texture_compression_astc_hdr: bool,
    pub(super) shader_image_int64_atomics: bool,
    pub(super) sampler_ycbcr_conversion: bool,
    pub(super) dynamic_rendering: bool,
    pub(super) robust_image_access: bool,
}

/// `plan` で立てた項目を 1 回の `vkGetPhysicalDeviceFeatures2` で読む。
/// 実効の版が 1.1 未満なら何も呼ばず、1.2 core の項目は版が 1.2 未満なら、1.3 core の `dynamic_rendering` は版が 1.3 未満なら落とす。
/// 拡張に属する項目（`atomic_float`・`astc_hdr`・`image_int64_atomic`・`image_robustness`）は、呼び出し側が門を通したときだけ立てる。
/// 1.1 core の項目（`sampler_ycbcr_conversion`）は、実効の版が 1.1 以上の門の後に拡張なしで読む。
/// 読む項目が無ければ呼ばない。
pub(super) fn read_features2(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    effective_version: u32,
    plan: Features2Plan,
) -> Features2Read {
    let mut read = Features2Read::default();
    if !api_version_at_least_1_1(effective_version) {
        return read;
    }
    #[cfg(any(feature = "fault-injection", feature = "vulkan-shader-arith"))]
    let core12 = api_version_at_least_1_2(effective_version);
    let core13 = api_version_at_least_1_3(effective_version);
    let mut any = false;
    let mut features2 = vk::PhysicalDeviceFeatures2::default();
    #[cfg(feature = "fault-injection")]
    let mut timeline = vk::PhysicalDeviceTimelineSemaphoreFeatures::default();
    #[cfg(feature = "fault-injection")]
    if plan.timeline_semaphore && core12 {
        features2 = features2.push_next(&mut timeline);
        any = true;
    }
    #[cfg(feature = "vulkan-shader-arith")]
    let mut f16 = vk::PhysicalDeviceShaderFloat16Int8Features::default();
    #[cfg(feature = "vulkan-shader-arith")]
    let mut storage = vk::PhysicalDevice16BitStorageFeatures::default();
    #[cfg(feature = "vulkan-shader-arith")]
    let mut atomic = vk::PhysicalDeviceShaderAtomicFloatFeaturesEXT::default();
    #[cfg(feature = "vulkan-shader-arith")]
    {
        if plan.float16_int8 && core12 {
            features2 = features2.push_next(&mut f16);
            any = true;
        }
        if plan.storage_16bit && core12 {
            features2 = features2.push_next(&mut storage);
            any = true;
        }
        if plan.atomic_float {
            features2 = features2.push_next(&mut atomic);
            any = true;
        }
    }
    let mut hdr = vk::PhysicalDeviceTextureCompressionASTCHDRFeatures::default();
    if plan.astc_hdr {
        features2 = features2.push_next(&mut hdr);
        any = true;
    }
    let mut int64 = vk::PhysicalDeviceShaderImageAtomicInt64FeaturesEXT::default();
    if plan.image_int64_atomic {
        features2 = features2.push_next(&mut int64);
        any = true;
    }
    let mut ycbcr = vk::PhysicalDeviceSamplerYcbcrConversionFeatures::default();
    if plan.sampler_ycbcr_conversion {
        features2 = features2.push_next(&mut ycbcr);
        any = true;
    }
    let mut dynamic = vk::PhysicalDeviceDynamicRenderingFeatures::default();
    if plan.dynamic_rendering && core13 {
        features2 = features2.push_next(&mut dynamic);
        any = true;
    }
    let mut image_robustness = vk::PhysicalDeviceImageRobustnessFeatures::default();
    if plan.image_robustness {
        features2 = features2.push_next(&mut image_robustness);
        any = true;
    }
    if !any {
        return read;
    }
    // SAFETY: `instance` は生きている instance、`physical` はその instance が列挙した物理 device。
    // 実効の版が 1.1 以上であることを上で確かめたので、1.1 core の関数を拡張なしで使える。1.2 core の構造体は
    // 版が 1.2 以上のときだけ、1.3 core の `VkPhysicalDeviceDynamicRenderingFeatures` は版が 1.3 以上のときだけ
    // `pNext` へつなぐ（どちらもこの関数で確かめる）。拡張の構造体と ASTC の HDR・画像の範囲外のアクセスの守りの構造体は呼び出し側が確かめた後にだけつなぐ。
    // 1.1 core の構造体は上の版の門の後に拡張なしでつなぐ。
    // `features2` と鎖の構造体は呼び出しの間だけ生きる局所の値で、鎖は `features2` から始まる 1 本だけ
    // （つなげる型は ash の `push_next` が型で縛る）。書き込む先は `features2` とつないだ構造体だけ。
    unsafe { instance.get_physical_device_features2(physical, &mut features2) };
    #[cfg(feature = "fault-injection")]
    {
        read.timeline_semaphore =
            plan.timeline_semaphore && core12 && timeline.timeline_semaphore == vk::TRUE;
    }
    #[cfg(feature = "vulkan-shader-arith")]
    {
        read.shader_float16 = plan.float16_int8 && core12 && f16.shader_float16 == vk::TRUE;
        read.storage_buffer_16bit_access =
            plan.storage_16bit && core12 && storage.storage_buffer16_bit_access == vk::TRUE;
        read.shader_buffer_float32_atomic_add =
            plan.atomic_float && atomic.shader_buffer_float32_atomic_add == vk::TRUE;
    }
    read.texture_compression_astc_hdr =
        plan.astc_hdr && hdr.texture_compression_astc_hdr == vk::TRUE;
    read.shader_image_int64_atomics =
        plan.image_int64_atomic && int64.shader_image_int64_atomics == vk::TRUE;
    read.sampler_ycbcr_conversion =
        plan.sampler_ycbcr_conversion && ycbcr.sampler_ycbcr_conversion == vk::TRUE;
    read.dynamic_rendering =
        plan.dynamic_rendering && core13 && dynamic.dynamic_rendering == vk::TRUE;
    read.robust_image_access =
        plan.image_robustness && image_robustness.robust_image_access == vk::TRUE;
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(n: &CStr) -> vk::ExtensionProperties {
        vk::ExtensionProperties::default()
            .extension_name(n)
            .expect("short name")
    }

    #[test]
    fn image_int64_atomic_only_sets_just_its_own_item() {
        let plan = Features2Plan::image_int64_atomic_only();
        assert!(plan.image_int64_atomic);
        assert!(!plan.astc_hdr);
        let none = Features2Plan::default();
        assert!(!none.image_int64_atomic && !none.astc_hdr);
        assert!(!Features2Plan::astc_hdr_only().image_int64_atomic);
        assert!(!Features2Read::default().shader_image_int64_atomics);
    }

    #[test]
    fn sampler_ycbcr_conversion_only_sets_just_its_own_item() {
        let plan = Features2Plan::sampler_ycbcr_conversion_only();
        assert!(plan.sampler_ycbcr_conversion);
        assert!(!plan.astc_hdr && !plan.image_int64_atomic);
        let none = Features2Plan::default();
        assert!(!none.sampler_ycbcr_conversion);
        assert!(!Features2Plan::astc_hdr_only().sampler_ycbcr_conversion);
        assert!(!Features2Plan::image_int64_atomic_only().sampler_ycbcr_conversion);
        assert!(!Features2Read::default().sampler_ycbcr_conversion);
    }

    #[test]
    fn dynamic_rendering_only_sets_just_its_own_item() {
        let plan = Features2Plan::dynamic_rendering_only();
        assert!(plan.dynamic_rendering);
        assert!(!plan.astc_hdr && !plan.image_int64_atomic && !plan.sampler_ycbcr_conversion);
        assert!(!Features2Plan::default().dynamic_rendering);
        assert!(!Features2Plan::astc_hdr_only().dynamic_rendering);
        assert!(!Features2Plan::image_int64_atomic_only().dynamic_rendering);
        assert!(!Features2Plan::sampler_ycbcr_conversion_only().dynamic_rendering);
        #[cfg(feature = "fault-injection")]
        assert!(!Features2Plan::timeline_semaphore_only().dynamic_rendering);
        assert!(!Features2Read::default().dynamic_rendering);
    }

    #[test]
    fn image_robustness_only_sets_just_its_own_item() {
        let plan = Features2Plan::image_robustness_only();
        assert!(plan.image_robustness);
        assert!(!plan.astc_hdr && !plan.image_int64_atomic && !plan.sampler_ycbcr_conversion);
        assert!(!Features2Plan::default().image_robustness);
        assert!(!Features2Plan::astc_hdr_only().image_robustness);
        assert!(!Features2Read::default().robust_image_access);
    }

    /// 版・拡張の一覧・機能の値の組ごとに、返す値と、下位の 2 つの読みを呼ぶ回数を確かめる。
    #[test]
    fn capture_image_robustness_follows_version_extension_and_feature() {
        use std::cell::Cell;
        let run = |instance, physical, listed: Result<bool, vk::Result>, feature| {
            let (lists, reads) = (Cell::new(0), Cell::new(0));
            let got = capture_image_robustness(
                instance,
                physical,
                || {
                    lists.set(lists.get() + 1);
                    listed
                },
                || {
                    reads.set(reads.get() + 1);
                    feature
                },
            );
            (got.ok(), lists.get(), reads.get())
        };
        let value = |supported, needs_extension| {
            Some(ImageRobustnessCapture {
                supported,
                needs_extension,
            })
        };
        let (v10, v11, v12, v13) = (
            vk::API_VERSION_1_0,
            vk::API_VERSION_1_1,
            vk::API_VERSION_1_2,
            vk::API_VERSION_1_3,
        );
        for (i, p) in [(v10, v13), (v13, v10)] {
            assert_eq!(run(i, p, Ok(true), true), (value(None, false), 0, 0));
        }
        for feature in [false, true] {
            assert_eq!(
                run(v13, v13, Ok(true), feature),
                (value(Some(feature), false), 0, 1)
            );
            for v in [v11, v12] {
                assert_eq!(
                    run(v13, v, Ok(true), feature),
                    (value(Some(feature), feature), 1, 1)
                );
                assert_eq!(
                    run(v13, v, Ok(false), feature),
                    (value(Some(false), false), 1, 0)
                );
            }
        }
        let failed = run(v13, v12, Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY), true);
        assert_eq!(failed, (None, 1, 0));
    }

    #[test]
    fn extension_lookup_is_exact() {
        let name = c"VK_EXT_texture_compression_astc_hdr";
        assert!(has_extension(
            &[named(c"VK_KHR_swapchain"), named(name)],
            name
        ));
        assert!(!has_extension(
            &[named(c"VK_EXT_texture_compression_astc_hdr2")],
            name
        ));
        assert!(!has_extension(&[], name));
        let unterminated = vk::ExtensionProperties {
            extension_name: [1; vk::MAX_EXTENSION_NAME_SIZE],
            ..Default::default()
        };
        assert!(!has_extension(&[unterminated], name));
    }
}

/// `open_device` が `dynamicRendering` を有効にするかの、device の要る試験。
#[cfg(test)]
mod dynamic_rendering_device_tests {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};

    fn open(profile: Profile) -> super::super::VulkanDevice {
        super::super::open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    // REND-32
    #[cfg(feature = "graphics")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn graphics_device_enables_dynamic_rendering() {
        let device = open(Profile::Graphics);
        let version = device.capabilities.expect("capture").api_version;
        assert_eq!(ash::vk::api_version_variant(version), 0);
        assert!(
            (
                ash::vk::api_version_major(version),
                ash::vk::api_version_minor(version),
            ) >= (1, 3)
        );
        let read = super::read_features2(
            &device.native.instance,
            device.physical,
            version,
            super::Features2Plan::dynamic_rendering_only(),
        );
        assert!(read.dynamic_rendering);
        assert!(device.dynamic_rendering);
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn compute_only_device_leaves_dynamic_rendering_off() {
        let device = open(Profile::ComputeOnly);
        assert!(!device.dynamic_rendering);
    }
}
