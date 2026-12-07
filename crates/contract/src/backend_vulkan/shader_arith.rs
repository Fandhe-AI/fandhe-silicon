//! feature `vulkan-shader-arith` のビルドだけで、device の作成時に f16・16bit storage・float の atomic の加算を有効にする
//! （TASK-942。説明は `docs/vulkan-shader-arith.md`）。
//!
//! 物理 device の対応を request ごとに 1 回だけ読み、対応する機能だけを互いに独立に有効にする。
//! 対応しない機能があっても作成は失敗させない。有効にする組は個別の構造体を `pNext` へつないで渡す。

use std::ffi::c_char;

use ash::vk;

use super::{
    ContractError, api_version_at_least_1_1, effective_api_version, version_parts, vk_failure,
};

/// 有効にする機能の組。3 つはそれぞれ独立に決まる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct ShaderArithFeatures {
    /// `shaderFloat16`。
    pub(super) shader_float16: bool,
    /// `storageBuffer16BitAccess`。
    pub(super) storage_buffer_16bit_access: bool,
    /// `shaderBufferFloat32AtomicAdd`。
    pub(super) shader_buffer_float32_atomic_add: bool,
}

/// 対応を読む範囲。版の門を通った側だけが真になる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReadPlan {
    /// 1.2 core の 2 つの構造体を読む。
    f16: bool,
    /// 拡張の構造体を読む（一覧に拡張があるときだけ）。
    atomic: bool,
}

/// 読んだ対応。読まなかった項目は偽。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct SupportSnapshot {
    shader_float16: bool,
    storage_buffer_16bit_access: bool,
    shader_buffer_float32_atomic_add: bool,
}

/// 項目を読む門の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// 実効の版が 1.2 以上。
    Core12,
    /// 実効の版が 1.1 以上で、拡張 `VK_EXT_shader_atomic_float` が一覧にある。
    ExtAtomicFloat,
}

/// 有効にする項目の 1 行。
struct Item {
    gate: Gate,
    supported: fn(&SupportSnapshot) -> bool,
    enable: fn(&mut ShaderArithFeatures),
}

/// 有効にする項目の表。項目を足すときはここに 1 行足す。
const ITEMS: [Item; 3] = [
    Item {
        gate: Gate::Core12,
        supported: |s| s.shader_float16,
        enable: |f| f.shader_float16 = true,
    },
    Item {
        gate: Gate::Core12,
        supported: |s| s.storage_buffer_16bit_access,
        enable: |f| f.storage_buffer_16bit_access = true,
    },
    Item {
        gate: Gate::ExtAtomicFloat,
        supported: |s| s.shader_buffer_float32_atomic_add,
        enable: |f| f.shader_buffer_float32_atomic_add = true,
    },
];

/// 選んだ結果。
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ShaderArithSelection {
    /// 有効にする組。
    pub(super) enabled: ShaderArithFeatures,
}

/// 版が 1.2 以上か。variant が 0 以外は偽。
fn api_version_at_least_1_2(v: u32) -> bool {
    let (variant, major, minor, _) = version_parts(v);
    variant == 0 && (major, minor) >= (1, 2)
}

/// 拡張の一覧に `VK_EXT_shader_atomic_float` があるか。NUL で終わらない名前の項目は無いものとして扱う。
fn lists_atomic_float(props: &[vk::ExtensionProperties]) -> bool {
    props.iter().any(|p| {
        p.extension_name_as_c_str()
            .is_ok_and(|name| name == vk::EXT_SHADER_ATOMIC_FLOAT_NAME)
    })
}

/// 有効にする組を選ぶ純粋な部分。`list_extensions` は実効の版が 1.1 以上のときだけ 1 回呼び、
/// `read_support` は読む範囲が空でないときだけ 1 回呼ぶ。
/// 拡張の一覧の取得の失敗は `Err` で返す（拡張が無いだけなら `Ok` で atomic の加算だけを有効にしない）。
fn select(
    instance_version: u32,
    physical_version: u32,
    list_extensions: impl FnOnce() -> Result<bool, vk::Result>,
    read_support: impl FnOnce(ReadPlan) -> SupportSnapshot,
) -> Result<ShaderArithSelection, ContractError> {
    let version = effective_api_version(instance_version, physical_version);
    let atomic = if api_version_at_least_1_1(version) {
        list_extensions().map_err(|e| vk_failure("enumerate_device_extension_properties", e))?
    } else {
        false
    };
    let plan = ReadPlan {
        f16: api_version_at_least_1_2(version),
        atomic,
    };
    let mut enabled = ShaderArithFeatures::default();
    if plan.f16 || plan.atomic {
        let snapshot = read_support(plan);
        for item in &ITEMS {
            let open = match item.gate {
                Gate::Core12 => plan.f16,
                Gate::ExtAtomicFloat => plan.atomic,
            };
            if open && (item.supported)(&snapshot) {
                (item.enable)(&mut enabled);
            }
        }
    }
    Ok(ShaderArithSelection { enabled })
}

/// 物理 device の対応を読んで有効にする組を選ぶ。`open_device` が request ごとに 1 回呼ぶ。
pub(super) fn select_for(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    instance_version: u32,
    physical_version: u32,
) -> Result<ShaderArithSelection, ContractError> {
    select(
        instance_version,
        physical_version,
        || {
            // SAFETY: `instance` は生きている instance、`physical` はその instance が列挙した物理 device。
            // 層の指定は無い（null）ので、拡張の一覧は device 全体のものを返す。実効の版が 1.1 以上のときだけ呼ぶ。
            let props = unsafe { instance.enumerate_device_extension_properties(physical) }?;
            Ok(lists_atomic_float(&props))
        },
        |plan| {
            let mut f16 = vk::PhysicalDeviceShaderFloat16Int8Features::default();
            let mut storage = vk::PhysicalDevice16BitStorageFeatures::default();
            let mut atomic = vk::PhysicalDeviceShaderAtomicFloatFeaturesEXT::default();
            let mut features2 = vk::PhysicalDeviceFeatures2::default();
            if plan.f16 {
                features2 = features2.push_next(&mut f16).push_next(&mut storage);
            }
            if plan.atomic {
                features2 = features2.push_next(&mut atomic);
            }
            // SAFETY: `instance` は生きている instance、`physical` はその instance が列挙した物理 device。
            // 実効の版が 1.1 以上のときだけ呼ぶので、1.1 core の関数を拡張なしで使える。1.2 core の 2 つの構造体は
            // 実効の版が 1.2 以上のとき、拡張の構造体は一覧で拡張を確かめた後にだけ `pNext` へつなぐ。
            // `features2` と鎖の構造体は呼び出しの間だけ生きる局所の値で、つなげる型は ash の `push_next` が型で縛る。
            // 書き込む先は `features2` とつないだ構造体だけ。
            unsafe { instance.get_physical_device_features2(physical, &mut features2) };
            SupportSnapshot {
                shader_float16: plan.f16 && f16.shader_float16 == vk::TRUE,
                storage_buffer_16bit_access: plan.f16
                    && storage.storage_buffer16_bit_access == vk::TRUE,
                shader_buffer_float32_atomic_add: plan.atomic
                    && atomic.shader_buffer_float32_atomic_add == vk::TRUE,
            }
        },
    )
}

/// device の作成の `pNext` の鎖と拡張名の列を持つ局所の値。`create_device` の呼び出しの間だけ生かす。
/// 有効にする欄だけを真にし、ほかの欄は既定の値（偽）のままにする。
pub(super) struct CreateChain {
    storage_16bit: Option<vk::PhysicalDevice16BitStorageFeatures<'static>>,
    float16: Option<vk::PhysicalDeviceShaderFloat16Int8Features<'static>>,
    atomic_float: Option<vk::PhysicalDeviceShaderAtomicFloatFeaturesEXT<'static>>,
    extension_names: Vec<*const c_char>,
}

impl CreateChain {
    /// 有効にする組から鎖の部品を作る。組が空なら構造体も拡張名も持たない。
    pub(super) fn new(enabled: ShaderArithFeatures) -> Self {
        Self {
            storage_16bit: enabled.storage_buffer_16bit_access.then(|| {
                vk::PhysicalDevice16BitStorageFeatures::default().storage_buffer16_bit_access(true)
            }),
            float16: enabled.shader_float16.then(|| {
                vk::PhysicalDeviceShaderFloat16Int8Features::default().shader_float16(true)
            }),
            atomic_float: enabled.shader_buffer_float32_atomic_add.then(|| {
                vk::PhysicalDeviceShaderAtomicFloatFeaturesEXT::default()
                    .shader_buffer_float32_atomic_add(true)
            }),
            extension_names: if enabled.shader_buffer_float32_atomic_add {
                vec![vk::EXT_SHADER_ATOMIC_FLOAT_NAME.as_ptr()]
            } else {
                Vec::new()
            },
        }
    }

    /// 持っている構造体だけを `info` の `pNext` へつなぐ。拡張名は atomic の加算を有効にするときだけ設定する。
    pub(super) fn attach<'a>(
        &'a mut self,
        mut info: vk::DeviceCreateInfo<'a>,
    ) -> vk::DeviceCreateInfo<'a> {
        let Self {
            storage_16bit,
            float16,
            atomic_float,
            extension_names,
        } = self;
        if let Some(s) = storage_16bit {
            info = info.push_next(s);
        }
        if let Some(s) = float16 {
            info = info.push_next(s);
        }
        if let Some(s) = atomic_float {
            info = info.push_next(s).enabled_extension_names(extension_names);
        }
        info
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::ffi::c_void;

    const V1_0: u32 = vk::make_api_version(0, 1, 0, 0);
    const V1_1: u32 = vk::make_api_version(0, 1, 1, 0);
    const V1_2: u32 = vk::make_api_version(0, 1, 2, 0);
    const V1_3: u32 = vk::make_api_version(0, 1, 3, 0);

    fn snapshot(bits: u8) -> SupportSnapshot {
        SupportSnapshot {
            shader_float16: bits & 1 != 0,
            storage_buffer_16bit_access: bits & 2 != 0,
            shader_buffer_float32_atomic_add: bits & 4 != 0,
        }
    }

    /// 実効の版の段（0: 1.1 未満 / 1: 1.1 / 2: 1.2 以上）。
    fn level(instance: u32, physical: u32) -> u8 {
        let m = instance.min(physical);
        if m >= V1_2 {
            2
        } else if m >= V1_1 {
            1
        } else {
            0
        }
    }

    #[test]
    // 選び方は 3 つの機能を独立に、版の門と拡張の有無の内側でだけ有効にする。
    fn selection_matches_independent_expectation() {
        for (iv, pv) in [
            (V1_1, V1_1),
            (V1_2, V1_2),
            (V1_3, V1_3),
            (V1_3, V1_1),
            (V1_1, V1_3),
            (V1_3, V1_2),
            (V1_0, V1_3),
        ] {
            for ext in [true, false] {
                for bits in 0..8u8 {
                    let sel = select(iv, pv, || Ok(ext), |_| snapshot(bits)).unwrap();
                    let lv = level(iv, pv);
                    let want = ShaderArithFeatures {
                        shader_float16: lv >= 2 && bits & 1 != 0,
                        storage_buffer_16bit_access: lv >= 2 && bits & 2 != 0,
                        shader_buffer_float32_atomic_add: lv >= 1 && ext && bits & 4 != 0,
                    };
                    assert_eq!(
                        sel.enabled, want,
                        "iv={iv:#x} pv={pv:#x} ext={ext} bits={bits}"
                    );
                }
            }
        }
    }

    #[test]
    // 1.0 と variant が 0 以外の版では何も有効にしない。
    fn old_or_foreign_versions_enable_nothing() {
        let foreign = vk::make_api_version(1, 1, 3, 0);
        for (iv, pv) in [(V1_0, V1_0), (foreign, V1_3), (V1_3, foreign)] {
            let sel = select(iv, pv, || Ok(true), |_| snapshot(7)).unwrap();
            assert_eq!(sel.enabled, ShaderArithFeatures::default());
        }
    }

    #[test]
    // 下位の呼び出しは門の外では呼ばれず、どの入力でも 1 回以下。
    fn closures_are_called_only_inside_their_gates() {
        for (iv, pv) in [(V1_0, V1_0), (V1_1, V1_3), (V1_2, V1_2), (V1_3, V1_3)] {
            for ext in [true, false] {
                let lists = Cell::new(0u32);
                let reads = Cell::new(0u32);
                let plans = Cell::new(Vec::new());
                let _ = select(
                    iv,
                    pv,
                    || {
                        lists.set(lists.get() + 1);
                        Ok(ext)
                    },
                    |plan| {
                        reads.set(reads.get() + 1);
                        let mut v = plans.take();
                        v.push(plan);
                        plans.set(v);
                        snapshot(7)
                    },
                );
                let lv = level(iv, pv);
                assert_eq!(lists.get(), u32::from(lv >= 1));
                assert_eq!(reads.get(), u32::from(lv >= 2 || (lv >= 1 && ext)));
                for plan in plans.take() {
                    assert_eq!(plan.f16, lv >= 2);
                    assert_eq!(plan.atomic, lv >= 1 && ext);
                }
            }
        }
    }

    #[test]
    // 拡張の一覧の取得の失敗は Err で伝わり、機能の対応は読まない。拡張が無いだけなら Ok で atomic だけ無効。
    fn extension_list_failure_is_propagated() {
        let e = vk::Result::ERROR_OUT_OF_HOST_MEMORY;
        for v in [V1_1, V1_3] {
            let r = select(v, v, || Err(e), |_| panic!("must not read"));
            assert_eq!(
                r,
                Err(vk_failure("enumerate_device_extension_properties", e))
            );
        }
        let sel = select(V1_3, V1_3, || Ok(false), |_| snapshot(7)).unwrap();
        assert!(!sel.enabled.shader_buffer_float32_atomic_add);
        assert!(sel.enabled.shader_float16);
        // 版が 1.0 では一覧を取らないので、失敗の経路に入らない。
        assert!(select(V1_0, V1_0, || Err(e), |_| panic!("must not read")).is_ok());
    }

    #[test]
    fn extension_list_lookup() {
        let named = |n: &std::ffi::CStr| {
            vk::ExtensionProperties::default()
                .extension_name(n)
                .expect("short name")
        };
        assert!(lists_atomic_float(&[
            named(c"VK_KHR_swapchain"),
            named(c"VK_EXT_shader_atomic_float")
        ]));
        assert!(!lists_atomic_float(&[named(
            c"VK_EXT_shader_atomic_float2"
        )]));
        assert!(!lists_atomic_float(&[]));
        let unterminated = vk::ExtensionProperties {
            extension_name: [1; vk::MAX_EXTENSION_NAME_SIZE],
            ..Default::default()
        };
        assert!(!lists_atomic_float(&[unterminated]));
    }

    fn feature_sets() -> impl Iterator<Item = ShaderArithFeatures> {
        (0..8u8).map(|b| ShaderArithFeatures {
            shader_float16: b & 1 != 0,
            storage_buffer_16bit_access: b & 2 != 0,
            shader_buffer_float32_atomic_add: b & 4 != 0,
        })
    }

    fn addr<T>(v: &T) -> *const c_void {
        std::ptr::from_ref(v).cast()
    }

    #[derive(Debug, PartialEq, Clone, Copy)]
    enum Link {
        Storage,
        Float16,
        Atomic,
        Other,
    }

    /// 鎖の根から、ポインタの等しさだけでたどる。
    fn walk(root: *const c_void, chain: &CreateChain, other: Option<*const c_void>) -> Vec<Link> {
        let mut out = Vec::new();
        let mut cur = root;
        while !cur.is_null() {
            assert!(out.len() < 8, "chain is too long or cyclic");
            let (link, next) =
                if let Some(s) = chain.storage_16bit.as_ref().filter(|s| addr(*s) == cur) {
                    (Link::Storage, s.p_next)
                } else if let Some(s) = chain.float16.as_ref().filter(|s| addr(*s) == cur) {
                    (Link::Float16, s.p_next)
                } else if let Some(s) = chain.atomic_float.as_ref().filter(|s| addr(*s) == cur) {
                    (Link::Atomic, s.p_next)
                } else if other == Some(cur) {
                    (Link::Other, std::ptr::null_mut())
                } else {
                    panic!("unknown structure in the chain");
                };
            out.push(link);
            cur = next.cast_const();
        }
        out
    }

    #[test]
    // 組ごとに、つながる構造体・拡張名・pEnabledFeatures が期待どおりで、束ねた 1.1/1.2 の構造体は入らない。
    fn chain_matches_enabled_set() {
        for enabled in feature_sets() {
            let mut chain = CreateChain::new(enabled);
            let features = vk::PhysicalDeviceFeatures::default();
            let features_ptr = std::ptr::from_ref(&features);
            let info = chain.attach(vk::DeviceCreateInfo::default().enabled_features(&features));
            let (root, count, names, pef) = (
                info.p_next,
                info.enabled_extension_count,
                info.pp_enabled_extension_names,
                info.p_enabled_features,
            );
            let mut want = Vec::new();
            if enabled.shader_buffer_float32_atomic_add {
                want.push(Link::Atomic);
            }
            if enabled.shader_float16 {
                want.push(Link::Float16);
            }
            if enabled.storage_buffer_16bit_access {
                want.push(Link::Storage);
            }
            assert_eq!(walk(root, &chain, None), want, "{enabled:?}");
            assert_eq!(root.is_null(), want.is_empty());
            assert_eq!(pef, features_ptr);
            if enabled.shader_buffer_float32_atomic_add {
                assert_eq!(count, 1);
                assert_eq!(names, chain.extension_names.as_ptr());
                assert_eq!(
                    chain.extension_names[0],
                    vk::EXT_SHADER_ATOMIC_FLOAT_NAME.as_ptr()
                );
            } else {
                assert_eq!(count, 0);
                assert!(chain.extension_names.is_empty());
            }
            if let Some(s) = &chain.storage_16bit {
                assert!(s.s_type == vk::StructureType::PHYSICAL_DEVICE_16BIT_STORAGE_FEATURES);
            }
            if let Some(s) = &chain.float16 {
                assert!(
                    s.s_type == vk::StructureType::PHYSICAL_DEVICE_SHADER_FLOAT16_INT8_FEATURES
                );
            }
            if let Some(s) = &chain.atomic_float {
                assert!(
                    s.s_type == vk::StructureType::PHYSICAL_DEVICE_SHADER_ATOMIC_FLOAT_FEATURES_EXT
                );
            }
        }
    }

    #[test]
    // 有効にする欄だけが真で、ほかの欄は全部偽。
    fn only_listed_fields_are_enabled() {
        let c = CreateChain::new(ShaderArithFeatures {
            shader_float16: true,
            storage_buffer_16bit_access: true,
            shader_buffer_float32_atomic_add: true,
        });
        let f = c.float16.unwrap();
        assert_eq!((f.shader_float16, f.shader_int8), (vk::TRUE, vk::FALSE));
        let s = c.storage_16bit.unwrap();
        assert_eq!(s.storage_buffer16_bit_access, vk::TRUE);
        assert_eq!(s.uniform_and_storage_buffer16_bit_access, vk::FALSE);
        assert_eq!(s.storage_push_constant16, vk::FALSE);
        assert_eq!(s.storage_input_output16, vk::FALSE);
        let a = c.atomic_float.unwrap();
        assert_eq!(a.shader_buffer_float32_atomic_add, vk::TRUE);
        assert_eq!(a.shader_buffer_float32_atomics, vk::FALSE);
        assert_eq!(a.shader_buffer_float64_atomics, vk::FALSE);
        assert_eq!(a.shader_buffer_float64_atomic_add, vk::FALSE);
        assert_eq!(a.shader_shared_float32_atomics, vk::FALSE);
        assert_eq!(a.shader_shared_float32_atomic_add, vk::FALSE);
        assert_eq!(a.shader_image_float32_atomics, vk::FALSE);
        assert_eq!(a.shader_image_float32_atomic_add, vk::FALSE);
    }

    #[cfg(feature = "fault-injection")]
    #[test]
    // timeline semaphore の構造体と同居しても、鎖は 1 本で重複せず null で終わる。
    fn chain_coexists_with_timeline_features() {
        for enabled in feature_sets() {
            let mut chain = CreateChain::new(enabled);
            let mut timeline = vk::PhysicalDeviceTimelineSemaphoreFeatures::default();
            let t = addr(&timeline);
            let info = vk::DeviceCreateInfo::default().push_next(&mut timeline);
            let info = chain.attach(info);
            let root = info.p_next;
            let links = walk(root, &chain, Some(t));
            let n = [
                enabled.shader_float16,
                enabled.storage_buffer_16bit_access,
                enabled.shader_buffer_float32_atomic_add,
            ]
            .iter()
            .filter(|b| **b)
            .count();
            assert_eq!(links.len(), n + 1);
            assert_eq!(links.iter().filter(|l| **l == Link::Other).count(), 1);
            assert_eq!(links.last(), Some(&Link::Other));
        }
    }

    fn open_compute() -> super::super::VulkanDevice {
        use fandhe_silicon_core::capability::BackendKind;
        use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
        let req = DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        super::super::open_device(&req).expect("open_device")
    }

    fn report(e: ShaderArithFeatures) {
        eprintln!(
            "shader_float16={} storage_buffer_16bit_access={} shader_buffer_float32_atomic_add={}",
            e.shader_float16, e.storage_buffer_16bit_access, e.shader_buffer_float32_atomic_add
        );
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    // 開いた device の組は、同じ物理 device から選び直した組と一致し、版の門と有効にしない項目を守る。
    fn opened_device_matches_selection_from_the_same_physical_device() {
        let device = open_compute();
        let held = device.shader_arith.enabled;
        let version = device.capabilities.expect("capture").api_version;
        let again = select_for(
            &device.native.instance,
            device.physical,
            device.app_api_version,
            version,
        )
        .expect("select_for");
        assert_eq!(again.enabled, held);
        let at_least = |major: u32, minor: u32| {
            (
                vk::api_version_major(version),
                vk::api_version_minor(version),
            ) >= (major, minor)
        };
        if !at_least(1, 2) {
            assert!(!held.shader_float16 && !held.storage_buffer_16bit_access);
        }
        if !at_least(1, 1) {
            assert!(!held.shader_buffer_float32_atomic_add);
        }
        let chain = CreateChain::new(held);
        if let Some(s) = &chain.storage_16bit {
            assert_eq!(s.uniform_and_storage_buffer16_bit_access, vk::FALSE);
            assert_eq!(s.storage_push_constant16, vk::FALSE);
            assert_eq!(s.storage_input_output16, vk::FALSE);
        }
        if let Some(s) = &chain.float16 {
            assert_eq!(s.shader_int8, vk::FALSE);
        }
        if let Some(s) = &chain.atomic_float {
            assert_eq!(s.shader_buffer_float32_atomics, vk::FALSE);
            assert_eq!(s.shader_shared_float32_atomics, vk::FALSE);
            assert_eq!(s.shader_shared_float32_atomic_add, vk::FALSE);
            assert_eq!(s.shader_image_float32_atomics, vk::FALSE);
            assert_eq!(s.shader_image_float32_atomic_add, vk::FALSE);
            assert_eq!(s.sparse_image_float32_atomics, vk::FALSE);
            assert_eq!(s.sparse_image_float32_atomic_add, vk::FALSE);
            assert_eq!(s.shader_buffer_float64_atomics, vk::FALSE);
            assert_eq!(s.shader_buffer_float64_atomic_add, vk::FALSE);
            assert_eq!(s.shader_shared_float64_atomics, vk::FALSE);
            assert_eq!(s.shader_shared_float64_atomic_add, vk::FALSE);
        }
        report(held);
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    // 続けて 2 回作っても同じ組になり、世代は増える。
    fn reopening_keeps_the_same_shader_arith_set() {
        use fandhe_silicon_core::device::Device;
        let first = open_compute();
        let set = first.shader_arith.enabled;
        let generation = first.generation();
        drop(first);
        let second = open_compute();
        assert_eq!(second.shader_arith.enabled, set);
        assert!(second.generation() > generation);
        report(second.shader_arith.enabled);
    }
}
