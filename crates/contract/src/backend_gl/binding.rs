//! 束縛の配置を作り、宣言ごとに GL の slot を割り当てる子モジュール（TASK-2654 のポインタ）。
//!
//! 配置は宣言を写しただけの値で、GL の物を持たない。GL は呼ばない。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the GL layout constructors and storage_numbers have no caller in product code"
    )
)]

use std::collections::{BTreeMap, BTreeSet};

use fandhe_silicon_core::binding::{
    BindGroupLayout, BindGroupLayoutDescriptor, BindingDeclaration, BindingType, BufferBindingType,
    PipelineLayout, PipelineLayoutDescriptor,
};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::{FEATURE_EXPERIMENTAL_RAY_QUERY, FEATURE_EXTERNAL_TEXTURE};

use super::texture::insufficient;

/// slot を持たない束縛の番号の印。割り当てる slot は、必ずこれより小さい。
pub(super) const UNUSED: u8 = !0;

/// slot を別々に数える種類。
#[derive(Debug, Clone, Copy)]
enum SlotKind {
    Sampler,
    Texture,
    Image,
    UniformBuffer,
    StorageBuffer,
}

/// 種類の数。
const KINDS: usize = SlotKind::StorageBuffer as usize + 1;

impl SlotKind {
    /// 束縛の種類から選ぶ。GL が持たない種類は、足りない機能を載せた `CapabilityInsufficient`。
    fn of(ty: &BindingType) -> Result<Self, ContractError> {
        match ty {
            BindingType::Sampler { .. } => Ok(Self::Sampler),
            BindingType::Texture { .. } => Ok(Self::Texture),
            BindingType::StorageTexture { .. } => Ok(Self::Image),
            BindingType::Buffer {
                ty: BufferBindingType::Uniform,
                ..
            } => Ok(Self::UniformBuffer),
            BindingType::Buffer {
                ty: BufferBindingType::Storage { .. },
                ..
            } => Ok(Self::StorageBuffer),
            BindingType::AccelerationStructure { .. } => {
                Err(insufficient(FEATURE_EXPERIMENTAL_RAY_QUERY))
            }
            BindingType::ExternalTexture { .. } => Err(insufficient(FEATURE_EXTERNAL_TEXTURE)),
            _ => Err(ContractError::Unsupported {
                op: "create_bind_group_layout",
                backend: BackendKind::Gl,
            }),
        }
    }
}

/// 1 つの束縛の組の、束縛の番号から slot への表。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct GroupSlots(BTreeMap<u32, u8>);

impl GroupSlots {
    /// `binding` の先頭の slot。宣言に無い番号は `UNUSED`。配列の要素は、先頭から続く slot を使う。
    pub(super) fn slot(&self, binding: u32) -> u8 {
        self.0.get(&binding).copied().unwrap_or(UNUSED)
    }
}

/// 束縛の組の配置を作る。宣言と旗を写す。
///
/// - エラー: GL が持たない種類の束縛は `CapabilityInsufficient`、番号の重なりは `InvalidArgument`。
/// - 宣言の数と番号の上限は照らさない（`validate_bind_group_layout_limits` が照らす）。
pub(super) fn create_bind_group_layout(
    device_id: u64,
    desc: &BindGroupLayoutDescriptor<'_>,
) -> Result<BindGroupLayout, ContractError> {
    declarations(desc.entries)?;
    Ok(BindGroupLayout::__backend_new(device_id, desc))
}

/// 宣言を束縛の番号で引く表にする。エラーは `create_bind_group_layout` と同じ。
pub(super) fn declarations(
    entries: &[BindingDeclaration],
) -> Result<BTreeMap<u32, &BindingDeclaration>, ContractError> {
    let mut table = BTreeMap::new();
    for entry in entries {
        SlotKind::of(&entry.ty)?;
        insert_new(&mut table, entry.binding, entry)?;
    }
    Ok(table)
}

/// パイプラインの配置を作る。束縛の組の配置を写す。
///
/// - エラー: ほかの device の配置があれば `DeviceMismatch`。ほかは `assign_slots` と同じ。
/// - グループの数と `immediate_size` は照らさない。
pub(super) fn create_pipeline_layout(
    device_id: u64,
    desc: &PipelineLayoutDescriptor<'_>,
) -> Result<PipelineLayout, ContractError> {
    let mut groups = desc.bind_group_layouts.iter().flatten();
    if groups.any(|group| group.__backend_device_id() != device_id) {
        return Err(ContractError::DeviceMismatch);
    }
    assign_slots(desc.bind_group_layouts.iter().copied())?;
    Ok(PipelineLayout::__backend_new(device_id, desc))
}

/// 束縛の組の番号の順に、種類ごとに 0 からの通しの slot を割り当てる。
///
/// - 戻り値: 束縛の組の番号ごとの表。配置が `None` の番号は `None`。
/// - エラー: GL が持たない種類の束縛は `CapabilityInsufficient`。番号の重なりと、1 つの種類の slot が 255 個を超えるときは `InvalidArgument`。
/// - 配置の値は誰でも作れるので、作ったときの照らしを当てにせず、ここでも同じことを照らす。
pub(super) fn assign_slots<'a>(
    groups: impl IntoIterator<Item = Option<&'a BindGroupLayout>>,
) -> Result<Vec<Option<GroupSlots>>, ContractError> {
    let mut used = [0; KINDS];
    let mut assign = |layout: &BindGroupLayout| assign_group(layout.entries(), &mut used);
    groups
        .into_iter()
        .map(|group| group.map(&mut assign).transpose())
        .collect()
}

/// 1 つの束縛の組の宣言に、並びの順で slot を割り当てる。`used` は種類ごとの使った数。
fn assign_group(
    entries: &[BindingDeclaration],
    used: &mut [u8; KINDS],
) -> Result<GroupSlots, ContractError> {
    let mut slots = BTreeMap::new();
    for entry in entries {
        let kind = SlotKind::of(&entry.ty)?;
        let used = &mut used[kind as usize];
        let first = *used;
        let count = entry.count.map_or(1, |count| count.get());
        // 使った数が `u8` に収まるので、先頭の slot は 254 以下で、`UNUSED` と重ならない。
        *used = u8::try_from(count)
            .ok()
            .and_then(|count| first.checked_add(count))
            .ok_or_else(|| {
                ContractError::InvalidArgument(format!(
                    "binding {} needs {count} {kind:?} slots after {first}, more than 255 in total",
                    entry.binding
                ))
            })?;
        insert_new(&mut slots, entry.binding, first)?;
    }
    Ok(GroupSlots(slots))
}

/// 表に無い番号を足す。既に在れば `InvalidArgument`。
fn insert_new<T>(
    table: &mut BTreeMap<u32, T>,
    binding: u32,
    value: T,
) -> Result<(), ContractError> {
    if table.insert(binding, value).is_some() {
        return Err(ContractError::InvalidArgument(format!(
            "binding {binding} is declared more than once"
        )));
    }
    Ok(())
}

/// storage のバッファの番号を決める。`slots`（`@binding`）の昇順に、重なりを除いて 0 からの通しの番号を付ける。
///
/// 戻り値は（`@binding`, 番号）の組で、`@binding` の昇順。
pub(super) fn storage_numbers(slots: &[u32]) -> Vec<(u32, u32)> {
    let slots: BTreeSet<_> = slots.iter().copied().collect();
    slots.into_iter().zip(0..).collect()
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use fandhe_silicon_core::binding::{
        BindGroupLayoutFlags, SamplerBindingType, ShaderStageSet, TextureSampleType,
        check_acceleration_structure_capability, check_external_texture_capability,
    };
    use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
    use fandhe_silicon_core::texture::{StorageTextureAccess, TextureViewDimension};
    use fandhe_silicon_core::texture_format::TextureFormat;

    use super::*;

    const DEVICE: u64 = 7;

    fn sampler() -> BindingType {
        BindingType::sampler(SamplerBindingType::Filtering)
    }

    fn texture() -> BindingType {
        BindingType::texture(TextureSampleType::Uint, TextureViewDimension::D2, false)
    }

    fn image() -> BindingType {
        BindingType::storage_texture(
            StorageTextureAccess::WriteOnly,
            TextureFormat::Rgba8Unorm,
            TextureViewDimension::D2,
        )
    }

    fn uniform() -> BindingType {
        BindingType::buffer(BufferBindingType::Uniform)
    }

    fn storage(read_only: bool) -> BindingType {
        BindingType::buffer(BufferBindingType::Storage { read_only })
    }

    fn one(binding: u32, ty: BindingType) -> BindingDeclaration {
        BindingDeclaration::new(binding, ShaderStageSet::COMPUTE, ty)
    }

    fn array(binding: u32, ty: BindingType, count: u32) -> BindingDeclaration {
        let mut declaration = one(binding, ty);
        declaration.count = NonZeroU32::new(count);
        declaration
    }

    /// 照らさずに作った配置。
    fn unchecked(entries: &[BindingDeclaration]) -> BindGroupLayout {
        BindGroupLayout::__backend_new(DEVICE, &BindGroupLayoutDescriptor::new(entries))
    }

    /// `groups` の順に割り当てた表。
    fn assigned(groups: &[Option<&[BindingDeclaration]>]) -> Vec<Option<GroupSlots>> {
        let layouts: Vec<_> = groups
            .iter()
            .map(|group| {
                group.map(|entries| {
                    let desc = BindGroupLayoutDescriptor::new(entries);
                    create_bind_group_layout(DEVICE, &desc).unwrap()
                })
            })
            .collect();
        let layouts: Vec<_> = layouts.iter().map(Option::as_ref).collect();
        let desc = PipelineLayoutDescriptor::new(&layouts, 0);
        let layout = create_pipeline_layout(DEVICE, &desc).unwrap();
        assign_slots(layout.bind_group_layouts().iter().map(Option::as_ref)).unwrap()
    }

    /// `slots` の `group` 番の表で、番号の並びの slot を読む。
    fn read<const N: usize>(
        slots: &[Option<GroupSlots>],
        group: usize,
        bindings: [u32; N],
    ) -> [u8; N] {
        let slots = slots[group].as_ref().unwrap();
        bindings.map(|binding| slots.slot(binding))
    }

    // GL-213
    #[test]
    fn layouts_keep_what_they_were_given() {
        let entries = [array(3, sampler(), 2), one(0, storage(true))];
        let desc = BindGroupLayoutDescriptor::new(&entries)
            .with_flags(BindGroupLayoutFlags::NON_UNIFORM_INDEXING);
        let group = create_bind_group_layout(DEVICE, &desc).unwrap();
        assert_eq!(group.entries(), entries);
        assert_eq!(group.flags(), desc.flags);
        assert_eq!(group.__backend_device_id(), DEVICE);

        let groups = [None, Some(&group)];
        let desc = PipelineLayoutDescriptor::new(&groups, 16);
        let layout = create_pipeline_layout(DEVICE, &desc).unwrap();
        assert_eq!(layout.bind_group_layouts(), [None, Some(group.clone())]);
        assert_eq!(layout.immediate_size(), 16);
        assert_eq!(layout.__backend_device_id(), DEVICE);
    }

    // GL-214
    #[test]
    fn each_kind_counts_from_zero_across_the_groups() {
        let first = [
            one(0, uniform()),
            one(1, texture()),
            one(2, sampler()),
            one(3, image()),
            one(4, storage(true)),
            one(5, storage(false)),
            one(6, texture()),
        ];
        // 番号の順ではなく、並びの順に数える。
        let second = [
            one(9, texture()),
            one(2, texture()),
            one(0, storage(false)),
            one(1, uniform()),
            one(4, image()),
            one(3, sampler()),
        ];
        let slots = assigned(&[Some(&first), None, Some(&second)]);
        assert_eq!(slots.len(), 3);
        assert_eq!(
            read(&slots, 0, [0, 1, 2, 3, 4, 5, 6]),
            [0, 0, 0, 0, 0, 1, 1]
        );
        assert_eq!(slots[1], None);
        assert_eq!(read(&slots, 2, [9, 2, 0, 1, 4, 3]), [2, 3, 2, 1, 1, 1]);
    }

    // GL-214
    #[test]
    fn an_array_takes_one_slot_for_each_element() {
        let first = [
            array(0, texture(), 3),
            array(1, sampler(), 1),
            one(2, texture()),
        ];
        let second = [one(0, texture()), one(1, sampler())];
        let slots = assigned(&[Some(&first), Some(&second)]);
        assert_eq!(read(&slots, 0, [0, 1, 2]), [0, 0, 3]);
        assert_eq!(read(&slots, 1, [0, 1]), [4, 1]);
    }

    // GL-214
    #[test]
    fn an_undeclared_binding_is_unused() {
        let entries = [one(1, uniform()), one(u32::MAX, uniform())];
        let slots = assigned(&[Some(&entries), Some(&[])]);
        assert_eq!(UNUSED, 0xFF);
        assert_eq!(
            read(&slots, 0, [0, 1, 2, u32::MAX - 1, u32::MAX]),
            [UNUSED, 0, UNUSED, UNUSED, 1]
        );
        // 宣言の無い配置は、`None` と違って表を持つ。
        assert_eq!(read(&slots, 1, [0]), [UNUSED]);
    }

    // GL-214
    #[test]
    fn a_kind_has_at_most_255_slots() {
        let check = |entries: &[BindingDeclaration]| {
            let layouts = [&entries[..1], &entries[1..]].map(unchecked);
            let slots = assign_slots(layouts.iter().map(Some));
            let desc = [Some(&layouts[0]), Some(&layouts[1])];
            let desc = PipelineLayoutDescriptor::new(&desc, 0);
            let created = create_pipeline_layout(DEVICE, &desc);
            assert_eq!(created.err(), slots.as_ref().err().cloned());
            slots
        };
        let full = [
            array(0, texture(), 254),
            one(1, texture()),
            array(2, sampler(), 255),
        ];
        assert_eq!(read(&check(&full).unwrap(), 1, [1, 2]), [254, 0]);

        for (first, second) in [(255, 1), (1, 255), (256, 1), (1, 256), (1, u32::MAX)] {
            let entries = [array(0, texture(), first), array(1, texture(), second)];
            assert!(
                matches!(check(&entries), Err(ContractError::InvalidArgument(_))),
                "{first} {second}"
            );
        }
    }

    /// どの機能も持たない device。
    struct Nothing;
    impl Capabilities for Nothing {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::Unsupported
        }
        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
    }

    // GL-215・GL-334
    #[test]
    fn kinds_gl_does_not_have_are_refused_by_every_layout() {
        let required = |_| CapabilityLevel::S2;
        let ray_query = check_acceleration_structure_capability(false, &Nothing, required);
        let external = check_external_texture_capability(&Nothing, required);
        assert_ne!(ray_query, external);
        for (ty, expected) in [
            (
                BindingType::acceleration_structure(false),
                ray_query.clone(),
            ),
            (BindingType::acceleration_structure(true), ray_query),
            (BindingType::external_texture(), external),
        ] {
            let expected = expected.unwrap_err();
            let entries = [one(0, uniform()), one(1, ty)];
            let desc = BindGroupLayoutDescriptor::new(&entries);
            assert_eq!(
                create_bind_group_layout(DEVICE, &desc),
                Err(expected.clone())
            );

            let layouts = [None, Some(&unchecked(&entries))];
            let desc = PipelineLayoutDescriptor::new(&layouts, 0);
            assert_eq!(create_pipeline_layout(DEVICE, &desc), Err(expected.clone()));
            assert_eq!(assign_slots(layouts), Err(expected));
        }
    }

    #[test]
    fn a_repeated_binding_is_rejected() {
        // 種類が違っても、同じ番号は 1 回だけ。
        for second in [uniform(), texture()] {
            let entries = [one(3, uniform()), one(0, uniform()), one(3, second)];
            let desc = BindGroupLayoutDescriptor::new(&entries);
            assert!(matches!(
                create_bind_group_layout(DEVICE, &desc),
                Err(ContractError::InvalidArgument(_))
            ));
            assert!(matches!(
                assign_slots([Some(&unchecked(&entries))]),
                Err(ContractError::InvalidArgument(_))
            ));
        }
        // 別の束縛の組の同じ番号は重なりではない。
        let entries = [one(3, uniform())];
        let slots = assigned(&[Some(&entries), Some(&entries)]);
        assert_eq!(read(&slots, 1, [3]), [1]);
    }

    #[test]
    fn storage_numbers_follow_the_slots_in_ascending_order() {
        assert_eq!(storage_numbers(&[]), []);
        assert_eq!(storage_numbers(&[7]), [(7, 0)]);
        assert_eq!(
            storage_numbers(&[0, 5, u32::MAX]),
            [(0, 0), (5, 1), (u32::MAX, 2)]
        );
        for slots in [
            [0, 2, 9],
            [0, 9, 2],
            [2, 0, 9],
            [2, 9, 0],
            [9, 0, 2],
            [9, 2, 0],
        ] {
            assert_eq!(
                storage_numbers(&slots),
                [(0, 0), (2, 1), (9, 2)],
                "{slots:?}"
            );
        }
    }

    #[test]
    fn a_repeated_slot_takes_one_storage_number() {
        assert_eq!(
            storage_numbers(&[9, 2, 9, 0, 2, 2]),
            [(0, 0), (2, 1), (9, 2)]
        );
    }

    #[test]
    fn a_layout_of_another_device_is_rejected() {
        let own = unchecked(&[]);
        let other = BindGroupLayout::__backend_new(8, &BindGroupLayoutDescriptor::new(&[]));
        let layouts = [Some(&own), None, Some(&other)];
        let desc = PipelineLayoutDescriptor::new(&layouts, 0);
        assert_eq!(
            create_pipeline_layout(DEVICE, &desc),
            Err(ContractError::DeviceMismatch)
        );
    }
}
