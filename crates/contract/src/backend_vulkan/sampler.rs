//! Vulkan の背後実装のサンプラーの作成（`TextureOps::create_sampler`）。
//!
//! 作る前に、記述子の値、能力の行、生きている数の上限の順に照らし、通った内容だけを `vkCreateSampler` へ渡す。
//! 異方性は有効にしない device を作るので、異方性の指定が 2 以上の記述子は問合せの値によらず拒む。
//! 表の項目は公開の解放の操作を持たず、device の `Drop` が `vkDestroySampler` で破棄する。
//! 下位の呼び出しは `SamplerCalls` の裏に置き、順と失敗の後の状態は device に触らない試験で確かめる。
//!
//! spec との対応: TASK-404（ポインタ表記。説明は `docs/vulkan-sampler-create.md`）。

use std::collections::BTreeMap;
use std::sync::PoisonError;

use ash::vk;
use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel};
use fandhe_silicon_core::capability_requirement::{Requirement, check_requirements};
use fandhe_silicon_core::downlevel_key::{
    DOWNLEVEL_ANISOTROPIC_FILTERING, DOWNLEVEL_COMPARISON_SAMPLERS,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::{
    FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER, FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO,
};
use fandhe_silicon_core::sampler::{
    AddressMode, CompareFunction, FilterMode, MipmapFilterMode, SamplerBorderColor,
    SamplerDescriptor, SamplerHandle,
};

use super::{BACKEND, VulkanDevice};
use checked::CheckedSampler;

/// 失敗の値に載せる操作の名前。
const OP: &str = "create_sampler";

/// 異方性の指定の上限。
const MAX_ANISOTROPY: u16 = 16;

/// device が持つサンプラーの表。識別子は 1 から払い出し、再利用しない。
#[derive(Default)]
pub(super) struct SamplerTable {
    last_id: u64,
    map: BTreeMap<u64, vk::Sampler>,
}

impl SamplerTable {
    /// 次に払い出す識別子。尽きていたら `None`。表は変えない。
    fn next_id(&self) -> Option<u64> {
        self.last_id.checked_add(1)
    }
}

/// 記述子の値を、次の順で最初の 1 件だけ `InvalidArgument` で拒む。
///
/// LOD の下限・上限が有限か、下限が 0 以上か、上限が下限以上か（等しいのは通る）、異方性の指定が 1〜16 か、
/// 異方性の指定が 2 以上のとき 3 つのフィルタが全部 `Linear` か。
fn validate_sampler_descriptor(desc: &SamplerDescriptor<'_>) -> Result<(), ContractError> {
    let invalid = |msg: &str| Err(ContractError::InvalidArgument(msg.to_string()));
    if !desc.lod_min_clamp.is_finite() {
        return invalid("sampler lod_min_clamp must be finite");
    }
    if !desc.lod_max_clamp.is_finite() {
        return invalid("sampler lod_max_clamp must be finite");
    }
    if desc.lod_min_clamp < 0.0 {
        return invalid("sampler lod_min_clamp must be at least 0");
    }
    if desc.lod_max_clamp < desc.lod_min_clamp {
        return invalid("sampler lod_max_clamp must be at least lod_min_clamp");
    }
    if desc.anisotropy_clamp == 0 {
        return invalid("sampler anisotropy_clamp must be at least 1");
    }
    if desc.anisotropy_clamp > MAX_ANISOTROPY {
        return invalid("sampler anisotropy_clamp must be at most 16");
    }
    if desc.anisotropy_clamp != 1
        && (desc.mag_filter != FilterMode::Linear
            || desc.min_filter != FilterMode::Linear
            || desc.mipmap_filter != MipmapFilterMode::Linear)
    {
        return invalid(
            "sampler anisotropy_clamp above 1 requires linear mag, min and mipmap filters",
        );
    }
    Ok(())
}

/// 能力に懸かる 4 行を、この順で device 自身の問合せに当てる。要る段階は `S1`。
///
/// 境界色が `Zero` でない `ClampToBorder`、境界色 `Zero`、異方性の指定が 2 以上、比較関数。異方性は問合せが満たしても拒む。
fn check_sampler_capabilities<C: Capabilities + ?Sized>(
    caps: &C,
    desc: &SamplerDescriptor<'_>,
) -> Result<(), ContractError> {
    let need = |feature| {
        check_requirements(
            caps,
            &[Requirement {
                feature,
                required: CapabilityLevel::S1,
            }],
        )
    };
    let axes = [
        desc.address_mode_u,
        desc.address_mode_v,
        desc.address_mode_w,
    ];
    if axes.contains(&AddressMode::ClampToBorder)
        && desc.border_color != Some(SamplerBorderColor::Zero)
    {
        need(FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER)?;
    }
    if desc.border_color == Some(SamplerBorderColor::Zero) {
        need(FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO)?;
    }
    if desc.anisotropy_clamp >= 2 {
        need(DOWNLEVEL_ANISOTROPIC_FILTERING)?;
        return Err(ContractError::CapabilityInsufficient {
            feature: DOWNLEVEL_ANISOTROPIC_FILTERING,
            required: CapabilityLevel::S1,
            actual: caps.query(DOWNLEVEL_ANISOTROPIC_FILTERING),
        });
    }
    if desc.compare.is_some() {
        need(DOWNLEVEL_COMPARISON_SAMPLERS)?;
    }
    Ok(())
}

fn unknown(field: &str) -> ContractError {
    ContractError::InvalidArgument(format!(
        "sampler {field} has a value this backend cannot map"
    ))
}

fn address_mode(mode: AddressMode) -> Result<vk::SamplerAddressMode, ContractError> {
    match mode {
        AddressMode::ClampToEdge => Ok(vk::SamplerAddressMode::CLAMP_TO_EDGE),
        AddressMode::Repeat => Ok(vk::SamplerAddressMode::REPEAT),
        AddressMode::MirrorRepeat => Ok(vk::SamplerAddressMode::MIRRORED_REPEAT),
        AddressMode::ClampToBorder => Ok(vk::SamplerAddressMode::CLAMP_TO_BORDER),
        _ => Err(unknown("address_mode")),
    }
}

fn filter(mode: FilterMode) -> Result<vk::Filter, ContractError> {
    match mode {
        FilterMode::Nearest => Ok(vk::Filter::NEAREST),
        FilterMode::Linear => Ok(vk::Filter::LINEAR),
        _ => Err(unknown("filter")),
    }
}

fn mipmap_mode(mode: MipmapFilterMode) -> Result<vk::SamplerMipmapMode, ContractError> {
    match mode {
        MipmapFilterMode::Nearest => Ok(vk::SamplerMipmapMode::NEAREST),
        MipmapFilterMode::Linear => Ok(vk::SamplerMipmapMode::LINEAR),
        _ => Err(unknown("mipmap_filter")),
    }
}

fn compare_op(function: CompareFunction) -> Result<vk::CompareOp, ContractError> {
    match function {
        CompareFunction::Never => Ok(vk::CompareOp::NEVER),
        CompareFunction::Less => Ok(vk::CompareOp::LESS),
        CompareFunction::Equal => Ok(vk::CompareOp::EQUAL),
        CompareFunction::LessEqual => Ok(vk::CompareOp::LESS_OR_EQUAL),
        CompareFunction::Greater => Ok(vk::CompareOp::GREATER),
        CompareFunction::NotEqual => Ok(vk::CompareOp::NOT_EQUAL),
        CompareFunction::GreaterEqual => Ok(vk::CompareOp::GREATER_OR_EQUAL),
        CompareFunction::Always => Ok(vk::CompareOp::ALWAYS),
        _ => Err(unknown("compare")),
    }
}

/// 境界色なしと `Zero` は透明な黒を明示で渡す。
fn border_color(color: Option<SamplerBorderColor>) -> Result<vk::BorderColor, ContractError> {
    match color {
        None | Some(SamplerBorderColor::Zero) | Some(SamplerBorderColor::TransparentBlack) => {
            Ok(vk::BorderColor::FLOAT_TRANSPARENT_BLACK)
        }
        Some(SamplerBorderColor::OpaqueBlack) => Ok(vk::BorderColor::FLOAT_OPAQUE_BLACK),
        Some(SamplerBorderColor::OpaqueWhite) => Ok(vk::BorderColor::FLOAT_OPAQUE_WHITE),
        Some(_) => Err(unknown("border_color")),
    }
}

/// 記述子から作るサンプラーの値。異方性は無効・最大 1.0、LOD の偏りは 0、座標は正規化、旗と `pNext` は無い。
fn sampler_create_info(
    desc: &SamplerDescriptor<'_>,
) -> Result<vk::SamplerCreateInfo<'static>, ContractError> {
    let mut info = vk::SamplerCreateInfo::default()
        .mag_filter(filter(desc.mag_filter)?)
        .min_filter(filter(desc.min_filter)?)
        .mipmap_mode(mipmap_mode(desc.mipmap_filter)?)
        .address_mode_u(address_mode(desc.address_mode_u)?)
        .address_mode_v(address_mode(desc.address_mode_v)?)
        .address_mode_w(address_mode(desc.address_mode_w)?)
        .mip_lod_bias(0.0)
        .anisotropy_enable(false)
        .max_anisotropy(1.0)
        .min_lod(desc.lod_min_clamp)
        .max_lod(desc.lod_max_clamp)
        .border_color(border_color(desc.border_color)?)
        .unnormalized_coordinates(false);
    match desc.compare {
        Some(function) => {
            info = info.compare_enable(true).compare_op(compare_op(function)?);
        }
        None => {
            info = info.compare_enable(false).compare_op(vk::CompareOp::NEVER);
        }
    }
    Ok(info)
}

/// 照らし終えた内容の型の置き場。欄をこの module に閉じ、`CheckedSampler` の値を `new` だけが作れるようにする。
mod checked {
    use ash::vk;
    use fandhe_silicon_core::capability::Capabilities;
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::sampler::SamplerDescriptor;

    use super::{check_sampler_capabilities, sampler_create_info, validate_sampler_descriptor};

    /// 記述子の値・能力の行を通り、写しを終えた作成の内容。`create_sampler` はこの値だけを受ける。
    pub(super) struct CheckedSampler(vk::SamplerCreateInfo<'static>);

    impl CheckedSampler {
        /// 記述子の値、能力の行、写しの順に照らし、通ったときだけ値を返す。
        pub(super) fn new<C: Capabilities + ?Sized>(
            caps: &C,
            desc: &SamplerDescriptor<'_>,
        ) -> Result<Self, ContractError> {
            validate_sampler_descriptor(desc)?;
            check_sampler_capabilities(caps, desc)?;
            Ok(Self(sampler_create_info(desc)?))
        }

        /// 照らし終えた作成の内容。
        pub(super) fn info(&self) -> &vk::SamplerCreateInfo<'static> {
            &self.0
        }
    }
}

/// 下位の呼び出し。実物は `VulkanSamplerCalls`、試験は記録するだけの値。
trait SamplerCalls {
    fn create_sampler(&self, checked: &CheckedSampler) -> Result<vk::Sampler, vk::Result>;
    fn destroy_sampler(&self, sampler: vk::Sampler);
}

/// 開いている device への下位の呼び出し。
struct VulkanSamplerCalls<'a> {
    device: &'a ash::Device,
}

impl SamplerCalls for VulkanSamplerCalls<'_> {
    fn create_sampler(&self, checked: &CheckedSampler) -> Result<vk::Sampler, vk::Result> {
        // SAFETY: `device` は生きている device。`info` は `CheckedSampler` が持つ局所の値で、`pNext` は無く、
        // 記述子の値・能力の行を通っている（異方性は無効、境界色は明示の値）。呼ぶ前に生きている数が
        // `maxSamplerAllocationCount` 未満であることを `create_and_register` が照らしている。
        unsafe { self.device.create_sampler(checked.info(), None) }
    }

    fn destroy_sampler(&self, sampler: vk::Sampler) {
        // SAFETY: `sampler` は同じ device が作り、表から外した値で、1 回だけ渡す。サンプラーを使う投入は作っておらず、
        // 呼び出し側（`release_on_drop`）は投入が残って待てなかったとき（`leak`）には呼ばない。`Native` が device を
        // 破棄する前に呼ぶ。
        unsafe { self.device.destroy_sampler(sampler, None) }
    }
}

/// 下位の失敗を契約のエラーへ写す。
fn sampler_failure(result: vk::Result, generation: u64) -> ContractError {
    match result {
        vk::Result::ERROR_OUT_OF_HOST_MEMORY | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY => {
            ContractError::AllocationFailed { requested_bytes: 0 }
        }
        vk::Result::ERROR_DEVICE_LOST => ContractError::DeviceLost { generation },
        other => ContractError::BackendFailure {
            op: OP,
            backend: BACKEND,
            detail: format!("{OP}: {other:?}"),
        },
    }
}

/// 数の上限と識別子を照らしてサンプラーを作り、表に入れて識別子を返す。拒否・失敗の後は表も `last_id` も変えない。
fn create_and_register(
    calls: &impl SamplerCalls,
    table: &mut SamplerTable,
    checked: &CheckedSampler,
    capacity: u32,
    generation: u64,
) -> Result<u64, ContractError> {
    if table.map.len() >= capacity as usize {
        return Err(ContractError::CapacityExceeded {
            op: OP,
            backend: BACKEND,
            capacity,
        });
    }
    let id = table
        .next_id()
        .ok_or(ContractError::AllocationFailed { requested_bytes: 0 })?;
    let sampler = calls
        .create_sampler(checked)
        .map_err(|result| sampler_failure(result, generation))?;
    table.last_id = id;
    table.map.insert(id, sampler);
    Ok(id)
}

/// device の破棄で、表に残るサンプラーを全部破棄する。`leak` のときは破棄せずに手放す。
pub(super) fn release_on_drop(device: &ash::Device, table: &mut SamplerTable, leak: bool) {
    release_all(&VulkanSamplerCalls { device }, table, leak);
}

fn release_all(calls: &impl SamplerCalls, table: &mut SamplerTable, leak: bool) {
    for sampler in std::mem::take(&mut table.map).into_values() {
        if !leak {
            calls.destroy_sampler(sampler);
        }
    }
}

impl VulkanDevice {
    /// ロストの照らし、記述子・能力・数の上限の順に照らしてから、サンプラーを 1 つ作る。
    ///
    /// 照らしの失敗は下位の作成を呼ばず、表も変えない。下位が `VK_ERROR_DEVICE_LOST` を返したときは device をロストへ移す。
    pub(super) fn create_sampler_impl(
        &self,
        desc: &SamplerDescriptor<'_>,
    ) -> Result<SamplerHandle, ContractError> {
        self.check_not_lost()?;
        let checked = CheckedSampler::new(self, desc)?;
        let Some(device) = self.native.device.as_ref() else {
            return Err(ContractError::DeviceUnavailable(
                "create_sampler: device is not open".to_string(),
            ));
        };
        let calls = VulkanSamplerCalls { device };
        let (result, generation) = {
            let mut table = self.samplers.lock().unwrap_or_else(PoisonError::into_inner);
            let generation = self.current_generation();
            let result = create_and_register(
                &calls,
                &mut table,
                &checked,
                self.max_sampler_allocation_count,
                generation,
            );
            if matches!(result, Err(ContractError::DeviceLost { .. })) {
                self.note_loss(vk::Result::ERROR_DEVICE_LOST);
            }
            (result, generation)
        };
        self.settle_observed_loss()?;
        let id = result?;
        Ok(SamplerHandle::__backend_new(generation, id, self.id))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use ash::vk::Handle;
    use fandhe_silicon_core::capability::{
        API_DEVICE_CREATE_SAMPLER, API_DEVICE_CREATE_TEXTURE, FeatureId, LimitsTable,
    };

    use super::super::{CapabilitySnapshot, vulkan_capability_of};
    use super::*;

    /// ash の型は `Debug` を持たないので、`==` で比べる `assert_eq!`。
    macro_rules! assert_eq {
        ($a:expr, $b:expr $(,)?) => {
            assert!($a == $b)
        };
    }

    /// 呼ばれた下位の呼び出しを記録し、作成に結果コードを差し込む。
    struct Recorder {
        created: RefCell<Vec<vk::SamplerCreateInfo<'static>>>,
        destroyed: RefCell<Vec<u64>>,
        fail: Option<vk::Result>,
    }

    impl Recorder {
        fn new() -> Self {
            Self {
                created: RefCell::new(Vec::new()),
                destroyed: RefCell::new(Vec::new()),
                fail: None,
            }
        }
        fn failing(result: vk::Result) -> Self {
            Self {
                fail: Some(result),
                ..Self::new()
            }
        }
        fn create_count(&self) -> usize {
            self.created.borrow().len()
        }
    }

    impl SamplerCalls for Recorder {
        fn create_sampler(&self, checked: &CheckedSampler) -> Result<vk::Sampler, vk::Result> {
            if let Some(result) = self.fail {
                return Err(result);
            }
            let mut created = self.created.borrow_mut();
            created.push(*checked.info());
            Ok(vk::Sampler::from_raw(created.len() as u64))
        }
        fn destroy_sampler(&self, sampler: vk::Sampler) {
            self.destroyed.borrow_mut().push(sampler.as_raw());
        }
    }

    const LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 1,
        max_dispatch_dims: [1, 1, 1],
        max_texture_size: 1,
    };

    /// 鍵ごとの段階を指定できる偽の能力。指定の無い鍵は `Unsupported`。
    struct FakeCaps(BTreeMap<&'static str, CapabilityLevel>);

    impl FakeCaps {
        fn all(level: CapabilityLevel) -> Self {
            Self(
                [
                    FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER,
                    FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO,
                    DOWNLEVEL_ANISOTROPIC_FILTERING,
                    DOWNLEVEL_COMPARISON_SAMPLERS,
                ]
                .into_iter()
                .map(|f| (f.0, level))
                .collect(),
            )
        }
        fn with(mut self, feature: FeatureId, level: CapabilityLevel) -> Self {
            self.0.insert(feature.0, level);
            self
        }
    }

    impl Capabilities for FakeCaps {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            self.0
                .get(feature.0)
                .copied()
                .unwrap_or(CapabilityLevel::Unsupported)
        }
        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }
    }

    fn base() -> SamplerDescriptor<'static> {
        SamplerDescriptor::default()
    }

    fn with(f: impl FnOnce(&mut SamplerDescriptor<'static>)) -> SamplerDescriptor<'static> {
        let mut d = base();
        f(&mut d);
        d
    }

    fn invalid_msg(r: Result<(), ContractError>) -> String {
        match r {
            Err(ContractError::InvalidArgument(m)) => m,
            _ => panic!("expected InvalidArgument"),
        }
    }

    fn checked(desc: &SamplerDescriptor<'_>) -> CheckedSampler {
        CheckedSampler::new(&FakeCaps::all(CapabilityLevel::S1), desc).unwrap()
    }

    #[test]
    fn descriptor_rules_reject_in_order() {
        assert!(
            invalid_msg(validate_sampler_descriptor(&with(
                |d| d.lod_min_clamp = f32::NAN
            )))
            .contains("lod_min_clamp must be finite")
        );
        assert!(
            invalid_msg(validate_sampler_descriptor(&with(
                |d| d.lod_max_clamp = f32::INFINITY
            )))
            .contains("lod_max_clamp must be finite")
        );
        assert!(
            invalid_msg(validate_sampler_descriptor(&with(
                |d| d.lod_min_clamp = -0.5
            )))
            .contains("lod_min_clamp must be at least 0")
        );
        assert!(
            invalid_msg(validate_sampler_descriptor(&with(|d| {
                d.lod_min_clamp = 2.0;
                d.lod_max_clamp = 1.0;
            })))
            .contains("lod_max_clamp must be at least lod_min_clamp")
        );
        assert!(
            invalid_msg(validate_sampler_descriptor(&with(
                |d| d.anisotropy_clamp = 0
            )))
            .contains("at least 1")
        );
        assert!(
            invalid_msg(validate_sampler_descriptor(&with(
                |d| d.anisotropy_clamp = 17
            )))
            .contains("at most 16")
        );
        assert!(
            invalid_msg(validate_sampler_descriptor(&with(
                |d| d.anisotropy_clamp = 2
            )))
            .contains("requires linear")
        );
        // 複数の違反は最初の 1 件。
        let first = with(|d| {
            d.lod_min_clamp = f32::NAN;
            d.anisotropy_clamp = 0;
        });
        assert!(
            invalid_msg(validate_sampler_descriptor(&first))
                .contains("lod_min_clamp must be finite")
        );
        let second = with(|d| {
            d.lod_min_clamp = -1.0;
            d.lod_max_clamp = -2.0;
        });
        assert!(invalid_msg(validate_sampler_descriptor(&second)).contains("at least 0"));
        // 境界は通る。
        for ok in [
            with(|d| {
                d.lod_min_clamp = 3.0;
                d.lod_max_clamp = 3.0;
            }),
            with(|d| d.anisotropy_clamp = 1),
            with(|d| {
                d.anisotropy_clamp = 16;
                d.mag_filter = FilterMode::Linear;
                d.min_filter = FilterMode::Linear;
                d.mipmap_filter = MipmapFilterMode::Linear;
            }),
            with(|d| {
                d.anisotropy_clamp = 2;
                d.mag_filter = FilterMode::Linear;
                d.min_filter = FilterMode::Linear;
                d.mipmap_filter = MipmapFilterMode::Linear;
            }),
        ] {
            assert!(validate_sampler_descriptor(&ok).is_ok());
        }
    }

    fn insufficient(r: Result<(), ContractError>) -> (FeatureId, CapabilityLevel, CapabilityLevel) {
        match r {
            Err(ContractError::CapabilityInsufficient {
                feature,
                required,
                actual,
            }) => (feature, required, actual),
            _ => panic!("expected CapabilityInsufficient"),
        }
    }

    #[test]
    fn capability_rows_reject_in_order() {
        let none = FakeCaps::all(CapabilityLevel::Unsupported);
        let border = with(|d| d.address_mode_v = AddressMode::ClampToBorder);
        let (f, req, act) = insufficient(check_sampler_capabilities(&none, &border));
        assert!(f == FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER);
        assert!(req == CapabilityLevel::S1 && act == CapabilityLevel::Unsupported);
        let zero = with(|d| d.border_color = Some(SamplerBorderColor::Zero));
        let (f, _, _) = insufficient(check_sampler_capabilities(&none, &zero));
        assert!(f == FEATURE_ADDRESS_MODE_CLAMP_TO_ZERO);
        let aniso = with(|d| d.anisotropy_clamp = 2);
        let (f, _, _) = insufficient(check_sampler_capabilities(&none, &aniso));
        assert!(f == DOWNLEVEL_ANISOTROPIC_FILTERING);
        let cmp = with(|d| d.compare = Some(CompareFunction::Less));
        let (f, _, _) = insufficient(check_sampler_capabilities(&none, &cmp));
        assert!(f == DOWNLEVEL_COMPARISON_SAMPLERS);
        // 順: 境界・Zero・異方性・比較が全部当たる記述子は先頭の行で拒まれる。
        let all = with(|d| {
            d.address_mode_u = AddressMode::ClampToBorder;
            d.border_color = None;
            d.anisotropy_clamp = 2;
            d.compare = Some(CompareFunction::Less);
        });
        let (f, _, _) = insufficient(check_sampler_capabilities(&none, &all));
        assert!(f == FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER);
        let partly = FakeCaps::all(CapabilityLevel::S1)
            .with(DOWNLEVEL_COMPARISON_SAMPLERS, CapabilityLevel::Unsupported);
        let (f, _, _) = insufficient(check_sampler_capabilities(&partly, &all));
        assert!(f == DOWNLEVEL_ANISOTROPIC_FILTERING);
        // 問合せが満たすとき、境界・Zero・比較は通り、異方性は問合せの値のまま拒まれる。
        let yes = FakeCaps::all(CapabilityLevel::S2);
        assert!(check_sampler_capabilities(&yes, &border).is_ok());
        assert!(check_sampler_capabilities(&yes, &zero).is_ok());
        assert!(check_sampler_capabilities(&yes, &cmp).is_ok());
        let (f, req, act) = insufficient(check_sampler_capabilities(&yes, &aniso));
        assert!(f == DOWNLEVEL_ANISOTROPIC_FILTERING);
        assert!(req == CapabilityLevel::S1 && act == CapabilityLevel::S2);
        // 境界色が Zero でない指定の ClampToBorder は Zero の行を要らない。
        let opaque = with(|d| {
            d.address_mode_u = AddressMode::ClampToBorder;
            d.border_color = Some(SamplerBorderColor::OpaqueBlack);
        });
        let only_border = FakeCaps::all(CapabilityLevel::Unsupported)
            .with(FEATURE_ADDRESS_MODE_CLAMP_TO_BORDER, CapabilityLevel::S1);
        assert!(check_sampler_capabilities(&only_border, &opaque).is_ok());
    }

    /// 本番の `create_sampler_impl` と同じ順（照らし → 作成と登録）を Recorder 経由で流す。
    fn create_via(
        calls: &Recorder,
        caps: &FakeCaps,
        desc: &SamplerDescriptor<'_>,
    ) -> Result<u64, ContractError> {
        let checked = CheckedSampler::new(caps, desc)?;
        create_and_register(calls, &mut SamplerTable::default(), &checked, 8, 1)
    }

    #[test]
    fn rejections_call_nothing() {
        let calls = Recorder::new();
        let s1 = FakeCaps::all(CapabilityLevel::S1);
        let none = FakeCaps::all(CapabilityLevel::Unsupported);
        let bad = with(|d| d.lod_min_clamp = -1.0);
        let aniso = with(|d| d.anisotropy_clamp = 2);
        let cmp = with(|d| d.compare = Some(CompareFunction::Always));
        assert!(create_via(&calls, &s1, &bad).is_err());
        assert!(create_via(&calls, &s1, &aniso).is_err());
        assert!(create_via(&calls, &none, &cmp).is_err());
        assert_eq!(calls.create_count(), 0);
        assert!(create_via(&calls, &s1, &base()).is_ok());
        assert_eq!(calls.create_count(), 1);
    }

    #[test]
    fn create_info_maps_every_value() {
        let modes = [
            (
                AddressMode::ClampToEdge,
                vk::SamplerAddressMode::CLAMP_TO_EDGE,
            ),
            (AddressMode::Repeat, vk::SamplerAddressMode::REPEAT),
            (
                AddressMode::MirrorRepeat,
                vk::SamplerAddressMode::MIRRORED_REPEAT,
            ),
            (
                AddressMode::ClampToBorder,
                vk::SamplerAddressMode::CLAMP_TO_BORDER,
            ),
        ];
        for (mode, expected) in modes {
            let u = sampler_create_info(&with(|d| d.address_mode_u = mode)).unwrap();
            let v = sampler_create_info(&with(|d| d.address_mode_v = mode)).unwrap();
            let w = sampler_create_info(&with(|d| d.address_mode_w = mode)).unwrap();
            assert_eq!(u.address_mode_u, expected);
            assert_eq!(v.address_mode_v, expected);
            assert_eq!(w.address_mode_w, expected);
            assert_eq!(u.address_mode_v, vk::SamplerAddressMode::CLAMP_TO_EDGE);
        }
        for (mode, expected) in [
            (FilterMode::Nearest, vk::Filter::NEAREST),
            (FilterMode::Linear, vk::Filter::LINEAR),
        ] {
            let mag = sampler_create_info(&with(|d| d.mag_filter = mode)).unwrap();
            let min = sampler_create_info(&with(|d| d.min_filter = mode)).unwrap();
            assert_eq!(mag.mag_filter, expected);
            assert_eq!(min.min_filter, expected);
        }
        for (mode, expected) in [
            (MipmapFilterMode::Nearest, vk::SamplerMipmapMode::NEAREST),
            (MipmapFilterMode::Linear, vk::SamplerMipmapMode::LINEAR),
        ] {
            let i = sampler_create_info(&with(|d| d.mipmap_filter = mode)).unwrap();
            assert_eq!(i.mipmap_mode, expected);
        }
        let compares = [
            (CompareFunction::Never, vk::CompareOp::NEVER),
            (CompareFunction::Less, vk::CompareOp::LESS),
            (CompareFunction::Equal, vk::CompareOp::EQUAL),
            (CompareFunction::LessEqual, vk::CompareOp::LESS_OR_EQUAL),
            (CompareFunction::Greater, vk::CompareOp::GREATER),
            (CompareFunction::NotEqual, vk::CompareOp::NOT_EQUAL),
            (
                CompareFunction::GreaterEqual,
                vk::CompareOp::GREATER_OR_EQUAL,
            ),
            (CompareFunction::Always, vk::CompareOp::ALWAYS),
        ];
        for (function, expected) in compares {
            let i = sampler_create_info(&with(|d| d.compare = Some(function))).unwrap();
            assert_eq!(i.compare_enable, vk::TRUE);
            assert_eq!(i.compare_op, expected);
        }
        let none = sampler_create_info(&base()).unwrap();
        assert_eq!(none.compare_enable, vk::FALSE);
        let colors = [
            (None, vk::BorderColor::FLOAT_TRANSPARENT_BLACK),
            (
                Some(SamplerBorderColor::Zero),
                vk::BorderColor::FLOAT_TRANSPARENT_BLACK,
            ),
            (
                Some(SamplerBorderColor::TransparentBlack),
                vk::BorderColor::FLOAT_TRANSPARENT_BLACK,
            ),
            (
                Some(SamplerBorderColor::OpaqueBlack),
                vk::BorderColor::FLOAT_OPAQUE_BLACK,
            ),
            (
                Some(SamplerBorderColor::OpaqueWhite),
                vk::BorderColor::FLOAT_OPAQUE_WHITE,
            ),
        ];
        for (color, expected) in colors {
            let i = sampler_create_info(&with(|d| d.border_color = color)).unwrap();
            assert_eq!(i.border_color, expected);
        }
        let lod = sampler_create_info(&with(|d| {
            d.lod_min_clamp = 1.5;
            d.lod_max_clamp = 7.25;
        }))
        .unwrap();
        assert!(lod.min_lod == 1.5 && lod.max_lod == 7.25);
        assert!(lod.mip_lod_bias == 0.0);
        assert_eq!(lod.anisotropy_enable, vk::FALSE);
        assert!(lod.max_anisotropy == 1.0);
        assert_eq!(lod.unnormalized_coordinates, vk::FALSE);
        assert!(lod.flags == vk::SamplerCreateFlags::empty());
        assert!(lod.p_next.is_null());
    }

    #[test]
    fn capacity_limit_and_state_after_rejection() {
        let calls = Recorder::new();
        let c = checked(&base());
        let mut table = SamplerTable::default();
        assert!(create_and_register(&calls, &mut table, &c, 2, 5).is_ok());
        assert!(create_and_register(&calls, &mut table, &c, 2, 5).is_ok());
        let err = create_and_register(&calls, &mut table, &c, 2, 5)
            .err()
            .unwrap();
        assert!(matches!(
            err,
            ContractError::CapacityExceeded {
                op: "create_sampler",
                capacity: 2,
                ..
            }
        ));
        assert!(table.map.len() == 2 && table.last_id == 2);
        assert!(calls.create_count() == 2);
        let failing = Recorder::failing(vk::Result::ERROR_INITIALIZATION_FAILED);
        let mut t2 = SamplerTable::default();
        assert!(create_and_register(&failing, &mut t2, &c, 8, 5).is_err());
        assert!(t2.map.is_empty() && t2.last_id == 0);
    }

    #[test]
    fn ids_start_at_one_and_exhaust() {
        let calls = Recorder::new();
        let c = checked(&base());
        let mut table = SamplerTable::default();
        assert!(create_and_register(&calls, &mut table, &c, 8, 1).unwrap() == 1);
        assert!(create_and_register(&calls, &mut table, &c, 8, 1).unwrap() == 2);
        let mut exhausted = SamplerTable {
            last_id: u64::MAX,
            ..SamplerTable::default()
        };
        let before = calls.create_count();
        let err = create_and_register(&calls, &mut exhausted, &c, 8, 1)
            .err()
            .unwrap();
        assert!(matches!(
            err,
            ContractError::AllocationFailed { requested_bytes: 0 }
        ));
        assert!(calls.create_count() == before && exhausted.map.is_empty());
    }

    #[test]
    fn failure_mapping() {
        for r in [
            vk::Result::ERROR_OUT_OF_HOST_MEMORY,
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        ] {
            assert!(matches!(
                sampler_failure(r, 4),
                ContractError::AllocationFailed { requested_bytes: 0 }
            ));
        }
        assert!(matches!(
            sampler_failure(vk::Result::ERROR_DEVICE_LOST, 4),
            ContractError::DeviceLost { generation: 4 }
        ));
        match sampler_failure(vk::Result::ERROR_TOO_MANY_OBJECTS, 4) {
            ContractError::BackendFailure {
                op,
                backend,
                detail,
            } => {
                assert!(op == "create_sampler" && backend == BACKEND);
                assert!(detail.starts_with("create_sampler: "));
            }
            _ => panic!("expected BackendFailure"),
        }
    }

    #[test]
    fn release_destroys_all_or_none() {
        let calls = Recorder::new();
        let c = checked(&base());
        let mut table = SamplerTable::default();
        for _ in 0..3 {
            create_and_register(&calls, &mut table, &c, 8, 1).unwrap();
        }
        release_all(&calls, &mut table, false);
        assert!(*calls.destroyed.borrow() == [1, 2, 3]);
        assert!(table.map.is_empty());
        let mut again = SamplerTable::default();
        for _ in 0..2 {
            create_and_register(&calls, &mut again, &c, 8, 1).unwrap();
        }
        calls.destroyed.borrow_mut().clear();
        release_all(&calls, &mut again, true);
        assert!(calls.destroyed.borrow().is_empty());
        assert!(again.map.is_empty());
    }

    #[test]
    fn create_keys_have_two_values() {
        let captured = CapabilitySnapshot {
            api_version: vk::API_VERSION_1_3,
            subgroup: None,
            formats: None,
            compression: None,
            out_of_bounds: None,
        };
        for (snapshot, level) in [
            (Some(&captured), CapabilityLevel::S2),
            (None, CapabilityLevel::S0),
        ] {
            for key in [
                API_DEVICE_CREATE_TEXTURE,
                API_DEVICE_CREATE_SAMPLER,
                fandhe_silicon_core::sampler::SAMPLER_SEPARATE_MIN_MAG_FILTER,
            ] {
                let q = vulkan_capability_of(snapshot, key);
                assert!(q.level == level);
                assert!(q.unsupported_reason.is_none());
                assert!(q.evidence.is_none());
            }
        }
    }
    /// 違うフィルタの鍵は、版によらずサンプラーを作る操作の鍵と同じ値。
    #[test]
    fn separate_filter_key_follows_the_create_sampler_key() {
        let snapshot = |api_version| CapabilitySnapshot {
            api_version,
            subgroup: None,
            formats: None,
            compression: None,
            out_of_bounds: None,
        };
        let old = snapshot(vk::API_VERSION_1_2);
        let new = snapshot(vk::API_VERSION_1_3);
        for captured in [None, Some(&old), Some(&new)] {
            assert_eq!(
                vulkan_capability_of(
                    captured,
                    fandhe_silicon_core::sampler::SAMPLER_SEPARATE_MIN_MAG_FILTER
                ),
                vulkan_capability_of(captured, API_DEVICE_CREATE_SAMPLER),
            );
        }
    }
}
