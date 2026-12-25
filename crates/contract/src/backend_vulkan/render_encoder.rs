//! Vulkan の描画の記録先の作成（TASK-872 のポインタ。説明は `docs/vulkan-render-encoder.md`）。
//!
//! 描画先を照らし、描画先の識別子と消去の値を device の記録先の表に入れる。command buffer は作らず、下位の API を呼ばない。

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::__BackendSharedEncoderCloser;
use fandhe_silicon_core::graphics::{DepthConfig, RenderEncoder};
use fandhe_silicon_core::render_target::RenderTargetHandle;

use super::{BACKEND, VulkanDevice};

/// `create_render_encoder` の消去の色。
pub(super) const DEFAULT_CLEAR_COLOR: [f32; 4] = [0.02, 0.02, 0.03, 1.0];

/// 描画先の表から引く、照らしに使う値。`depth` は深度の描画先だけが持つ。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TargetFacts {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) depth: Option<DepthConfig>,
}

/// 記録先を作る入力。`depth` が `None` なら色だけの記録先。
pub(super) struct EncoderRequest<'a> {
    /// 失敗の値に載せる操作の名前。
    pub(super) op: &'static str,
    pub(super) color: &'a RenderTargetHandle,
    pub(super) depth: Option<&'a RenderTargetHandle>,
    pub(super) clear_color: [f32; 4],
}

/// 記録先が指す描画先。描画先は寿命を延ばさないので、使う側は表をもう一度引く。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
struct RecordedTarget {
    id: u64,
    generation: u64,
}

impl RecordedTarget {
    fn of(handle: &RenderTargetHandle) -> Self {
        Self {
            id: handle.__backend_id(),
            generation: handle.__backend_generation(),
        }
    }
}

/// 記録先 1 つの内容。`depth` の設定は、作成で照らした時点の写し。
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(not(test), allow(dead_code))]
struct RenderRecord {
    color: RecordedTarget,
    clear_color: [f32; 4],
    depth: Option<(RecordedTarget, DepthConfig)>,
}

/// 記録先の表の中身。識別子は 1 から払い出し、項目を外した後も再利用しない。
#[derive(Default)]
struct RenderTable {
    last_id: u64,
    map: BTreeMap<u64, RenderRecord>,
}

impl RenderTable {
    /// 記録先を表に入れて識別子を返す。識別子が尽きたら `None` で、表を変えない。
    fn insert(&mut self, record: RenderRecord) -> Option<u64> {
        let id = self.last_id.checked_add(1)?;
        self.last_id = id;
        self.map.insert(id, record);
        Some(id)
    }
}

/// device が持つ、開いている記録先の表。`RenderEncoder` の破棄の hook を兼ねる。
///
/// 錠は項目の挿入と削除の間だけ取り、持つ間はほかの錠を取らず、記録先を破棄しない。記録先をどの錠の中で破棄しても待ち合わない。
/// 項目は Vulkan の handle を持たないので、device の破棄の後に記録先を破棄してもよい。
#[derive(Default)]
pub(super) struct OpenRenderEncoders {
    table: Mutex<RenderTable>,
}

impl OpenRenderEncoders {
    /// 表の錠を取る。poison されていても中身を使う。
    fn lock(&self) -> MutexGuard<'_, RenderTable> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 内容を表に入れ、破棄で項目を外す記録先を返す。識別子が尽きたら `None` で、表を変えない。
    fn open(
        self: &Arc<Self>,
        generation: u64,
        device_id: u64,
        record: RenderRecord,
    ) -> Option<RenderEncoder> {
        let id = self.lock().insert(record)?;
        let closer: Arc<dyn __BackendSharedEncoderCloser> = self.clone();
        Some(RenderEncoder::__backend_new_shared(
            generation, id, device_id, closer,
        ))
    }
}

impl __BackendSharedEncoderCloser for OpenRenderEncoders {
    /// 破棄された記録先の項目を外す。無ければ何もしない。
    fn close(&self, id: u64) {
        self.lock().map.remove(&id);
    }
}

/// 入力を照らし、表に入れる内容を返す。`find` は（世代, 識別子）から描画先の値を引く。
///
/// 照らす順は、2 つの handle の device の識別子（`DeviceMismatch`。`find` を呼ばない）、色と深度の順の表の引き、色の側が
/// 深度の描画先でないこと、深度の側が深度の描画先であること、大きさの一致、深度の消去の値が 0 以上 1 以下であること
/// （どれも `InvalidArgument`）。同じ描画先を両方に渡す形は、どちらかの側の種類の照らしに必ず当たる。
fn plan_record(
    request: &EncoderRequest<'_>,
    device_id: u64,
    find: impl Fn(u64, u64) -> Option<TargetFacts>,
) -> Result<RenderRecord, ContractError> {
    let op = request.op;
    let invalid = |cause: &str| ContractError::InvalidArgument(format!("{op}: {cause}"));
    if std::iter::once(request.color)
        .chain(request.depth)
        .any(|handle| handle.__backend_device_id() != device_id)
    {
        return Err(ContractError::DeviceMismatch);
    }
    let lookup = |handle: &RenderTargetHandle, unknown: &str| {
        find(handle.__backend_generation(), handle.__backend_id()).ok_or_else(|| invalid(unknown))
    };
    let color = lookup(request.color, "unknown color render target")?;
    let depth = match request.depth {
        Some(handle) => Some((
            RecordedTarget::of(handle),
            lookup(handle, "unknown depth render target")?,
        )),
        None => None,
    };
    if color.depth.is_some() {
        return Err(invalid("the color render target is a depth target"));
    }
    let depth = match depth {
        Some((target, facts)) => {
            let config = facts
                .depth
                .ok_or_else(|| invalid("the depth render target is not a depth target"))?;
            if (facts.width, facts.height) != (color.width, color.height) {
                return Err(invalid("the color and depth render targets differ in size"));
            }
            if !(0.0..=1.0).contains(&config.clear_value) {
                return Err(invalid("the depth clear value is outside 0 to 1"));
            }
            Some((target, config))
        }
        None => None,
    };
    Ok(RenderRecord {
        color: RecordedTarget::of(request.color),
        clear_color: request.clear_color,
        depth,
    })
}

impl VulkanDevice {
    /// 記録先を作る。拒んだときは表を変えず、当たった値を載せた識別子 0 の記録先を返す。
    pub(super) fn make_render_encoder(&self, request: &EncoderRequest<'_>) -> RenderEncoder {
        self.open_render_encoder(request).unwrap_or_else(|error| {
            RenderEncoder::__backend_new_rejected(self.current_generation(), 0, self.id, error)
        })
    }

    /// ロスト、描画先の順に照らし、記録先を表に入れて返す。描画先の表の錠は、記録先の表の錠を取る前に放す。
    fn open_render_encoder(
        &self,
        request: &EncoderRequest<'_>,
    ) -> Result<RenderEncoder, ContractError> {
        self.check_not_lost()?;
        let record = {
            let buffers = self.lock();
            plan_record(request, self.id, |generation, id| {
                buffers.targets.facts(generation, id)
            })?
        };
        self.renders
            .open(self.current_generation(), self.id, record)
            .ok_or_else(|| ContractError::BackendFailure {
                op: request.op,
                backend: BACKEND,
                detail: "render encoder ids are exhausted".into(),
            })
    }
}

#[cfg(test)]
mod tests {
    use fandhe_silicon_core::graphics::{CompareFunction, DepthFormat};

    use super::*;

    const OP: &str = "op";
    const DEVICE: u64 = 3;
    const GENERATION: u64 = 5;
    const CLEAR: [f32; 4] = [1.0, 0.5, 0.0, 0.25];

    fn config(clear_value: f32) -> DepthConfig {
        DepthConfig {
            format: DepthFormat::Depth32Float,
            clear_value,
            compare: CompareFunction::LessEqual,
            write_enabled: false,
        }
    }

    /// 1・2 は 8×4 の色、3 は 8×4 の深度、4 は幅、5 は高さだけが違う深度。6 以降は、消去の値だけが違う 8×4 の深度。
    const CLEAR_VALUES: [f32; 8] = [
        0.0,
        1.0,
        -f32::MIN_POSITIVE,
        1.000_000_1,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -0.0,
    ];

    fn find(generation: u64, id: u64) -> Option<TargetFacts> {
        let (width, height, depth) = match id {
            1 | 2 => (8, 4, None),
            3 => (8, 4, Some(config(0.5))),
            4 => (9, 4, Some(config(0.5))),
            5 => (8, 5, Some(config(0.5))),
            _ => {
                let index = usize::try_from(id.checked_sub(6)?).ok()?;
                (8, 4, Some(config(*CLEAR_VALUES.get(index)?)))
            }
        };
        (generation == GENERATION).then_some(TargetFacts {
            width,
            height,
            depth,
        })
    }

    fn handle(id: u64) -> RenderTargetHandle {
        RenderTargetHandle::__backend_new(GENERATION, id, DEVICE)
    }

    fn plan(
        color: &RenderTargetHandle,
        depth: Option<&RenderTargetHandle>,
    ) -> Result<RenderRecord, ContractError> {
        let request = EncoderRequest {
            op: OP,
            color,
            depth,
            clear_color: CLEAR,
        };
        plan_record(&request, DEVICE, find)
    }

    fn rejected(cause: &str) -> ContractError {
        ContractError::InvalidArgument(format!("{OP}: {cause}"))
    }

    fn recorded(id: u64) -> RecordedTarget {
        RecordedTarget {
            id,
            generation: GENERATION,
        }
    }

    #[test]
    fn a_plan_holds_the_targets_the_clear_color_and_the_depth_config() {
        assert_eq!(
            plan(&handle(2), None),
            Ok(RenderRecord {
                color: recorded(2),
                clear_color: CLEAR,
                depth: None,
            })
        );
        assert_eq!(
            plan(&handle(1), Some(&handle(3))),
            Ok(RenderRecord {
                color: recorded(1),
                clear_color: CLEAR,
                depth: Some((recorded(3), config(0.5))),
            })
        );
        // 消去の色は照らさないので、0 以上 1 以下の外の有限値もそのまま入る。
        let color = handle(1);
        let request = EncoderRequest {
            op: OP,
            color: &color,
            depth: None,
            clear_color: [-1.0, 2.0, 0.5, 100.0],
        };
        assert_eq!(
            plan_record(&request, DEVICE, find).map(|record| record.clear_color),
            Ok(request.clear_color)
        );
    }

    #[test]
    fn a_target_of_another_device_is_rejected_before_any_lookup() {
        let foreign = |id| RenderTargetHandle::__backend_new(GENERATION, id, DEVICE + 1);
        for (color, depth) in [
            (foreign(1), None),
            (foreign(1), Some(handle(3))),
            (handle(99), Some(foreign(3))),
        ] {
            let request = EncoderRequest {
                op: OP,
                color: &color,
                depth: depth.as_ref(),
                clear_color: CLEAR,
            };
            let result = plan_record(&request, DEVICE, |_, _| panic!("must not look up"));
            assert_eq!(result, Err(ContractError::DeviceMismatch));
        }
    }

    #[test]
    fn an_unknown_target_names_its_side_color_first() {
        let stale = |id| RenderTargetHandle::__backend_new(GENERATION - 1, id, DEVICE);
        let color = Err(rejected("unknown color render target"));
        let depth = Err(rejected("unknown depth render target"));
        assert_eq!(plan(&handle(99), None), color);
        assert_eq!(plan(&stale(1), None), color);
        assert_eq!(plan(&handle(99), Some(&handle(98))), color);
        assert_eq!(plan(&handle(1), Some(&handle(98))), depth);
        assert_eq!(plan(&handle(1), Some(&stale(3))), depth);
        // 色の側の種類の誤りより、深度の側の表の引きが先に当たる。
        assert_eq!(plan(&handle(3), Some(&handle(98))), depth);
    }

    #[test]
    fn a_target_of_the_wrong_kind_is_rejected_on_either_side() {
        let color = Err(rejected("the color render target is a depth target"));
        let depth = Err(rejected("the depth render target is not a depth target"));
        assert_eq!(plan(&handle(3), None), color);
        assert_eq!(plan(&handle(3), Some(&handle(1))), color);
        assert_eq!(plan(&handle(3), Some(&handle(3))), color);
        assert_eq!(plan(&handle(1), Some(&handle(1))), depth);
        assert_eq!(plan(&handle(1), Some(&handle(2))), depth);
    }

    #[test]
    fn targets_that_differ_in_width_or_height_are_rejected() {
        for id in [4, 5] {
            assert_eq!(
                plan(&handle(1), Some(&handle(id))),
                Err(rejected(
                    "the color and depth render targets differ in size"
                ))
            );
        }
    }

    #[test]
    fn a_depth_clear_value_outside_zero_to_one_is_rejected() {
        for (id, value) in (6..).zip(CLEAR_VALUES) {
            let result = plan(&handle(1), Some(&handle(id)));
            if [0.0, 1.0].contains(&value) {
                assert!(result.is_ok(), "{value}: {result:?}");
            } else {
                assert_eq!(
                    result,
                    Err(rejected("the depth clear value is outside 0 to 1")),
                    "{value}"
                );
            }
        }
    }

    #[test]
    fn the_table_issues_ids_from_one_and_never_wraps() {
        let record = plan(&handle(1), None).unwrap();
        let mut table = RenderTable::default();
        assert_eq!(table.insert(record), Some(1));
        assert_eq!(table.insert(record), Some(2));
        table.last_id = u64::MAX;
        assert_eq!(table.insert(record), None);
        assert_eq!(table.last_id, u64::MAX);
        assert_eq!(table.map.keys().copied().collect::<Vec<_>>(), [1, 2]);
    }

    /// 記録先を捨てると、その記録先の項目だけが表から外れ、識別子は使い回さない。hook を外した記録先は項目を残す。
    #[test]
    fn a_dropped_encoder_leaves_the_table() {
        let record = plan(&handle(1), None).unwrap();
        let open = Arc::new(OpenRenderEncoders::default());
        let ids = |open: &OpenRenderEncoders| open.lock().map.keys().copied().collect::<Vec<_>>();
        let make = || open.open(GENERATION, DEVICE, record).expect("open");
        let first = make();
        let second = make();
        assert_eq!(first.__backend_generation(), GENERATION);
        assert_eq!(first.__backend_device_id(), DEVICE);
        assert_eq!(first.__backend_rejected(), None);
        assert_eq!(ids(&open), [1, 2]);
        drop(first);
        assert_eq!(ids(&open), [2]);
        let mut third = make();
        assert_eq!(third.__backend_id(), 3);
        third.__backend_disarm_closer();
        drop(third);
        assert_eq!(ids(&open), [2, 3]);
        // device が持つ側を先に手放しても、記録先の破棄は表を引ける。
        let weak = Arc::downgrade(&open);
        drop(open);
        assert_eq!(ids(&weak.upgrade().expect("kept by the encoder")), [2, 3]);
        drop(second);
        assert!(weak.upgrade().is_none());
    }
}

/// 公開の口から記録先を作る、device の要る試験。
#[cfg(test)]
mod device_tests {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::graphics::{CompareFunction, DepthFormat, GraphicsOps, PixelFormat};

    use super::super::open_device;
    use super::*;

    const CLEAR: [f32; 4] = [1.0, 0.0, 0.5, 0.25];

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::Graphics,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    fn color(device: &VulkanDevice) -> RenderTargetHandle {
        device
            .create_offscreen_target(64, 32, PixelFormat::Rgba8Unorm)
            .expect("create_offscreen_target")
    }

    fn config(clear_value: f32) -> DepthConfig {
        DepthConfig {
            format: DepthFormat::Depth32Float,
            clear_value,
            compare: CompareFunction::Less,
            write_enabled: true,
        }
    }

    fn pair(
        device: &VulkanDevice,
        height: u32,
        clear_value: f32,
    ) -> (RenderTargetHandle, RenderTargetHandle) {
        device
            .create_offscreen_target_with_depth(
                64,
                height,
                PixelFormat::Rgba8Unorm,
                config(clear_value),
            )
            .expect("create_offscreen_target_with_depth")
    }

    /// 表にある、記録先の内容。
    fn record(device: &VulkanDevice, encoder: &RenderEncoder) -> Option<RenderRecord> {
        device
            .renders
            .lock()
            .map
            .get(&encoder.__backend_id())
            .copied()
    }

    /// 拒んだ記録先の形（識別子 0・自分の device）を照らし、持つ値を返す。
    fn rejection(device: &VulkanDevice, encoder: &RenderEncoder) -> ContractError {
        assert_eq!(encoder.__backend_id(), 0);
        assert_eq!(encoder.__backend_device_id(), device.id);
        encoder.__backend_rejected().expect("rejected").clone()
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn both_entry_points_record_their_targets_and_clear_values() {
        let device = open();
        let single = color(&device);
        let (paired, depth) = pair(&device, 32, 0.25);
        let first = device.create_render_encoder(&single);
        let second = device.create_render_encoder_with_depth(&paired, &depth, CLEAR);
        for (encoder, id) in [(&first, 1), (&second, 2)] {
            assert_eq!(encoder.__backend_rejected(), None);
            assert_eq!(encoder.__backend_id(), id);
            assert_eq!(encoder.__backend_device_id(), device.id);
            assert_eq!(encoder.__backend_generation(), device.current_generation());
        }
        assert_eq!(
            record(&device, &first),
            Some(RenderRecord {
                color: RecordedTarget::of(&single),
                clear_color: [0.02, 0.02, 0.03, 1.0],
                depth: None,
            })
        );
        assert_eq!(
            record(&device, &second),
            Some(RenderRecord {
                color: RecordedTarget::of(&paired),
                clear_color: CLEAR,
                depth: Some((RecordedTarget::of(&depth), config(0.25))),
            })
        );
        drop(first);
        assert_eq!(device.renders.lock().map.len(), 1);
        drop(second);
        assert!(device.renders.lock().map.is_empty());
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn rejected_encoders_hold_the_value_and_take_no_id() {
        let device = open();
        let other = open();
        let single = color(&device);
        let (paired, depth) = pair(&device, 32, 1.0);
        let (_, taller) = pair(&device, 33, 1.0);
        let (_, out_of_range) = pair(&device, 32, 1.5);
        let released = color(&device);
        let released_copy = RenderTargetHandle::__backend_new(
            released.__backend_generation(),
            released.__backend_id(),
            released.__backend_device_id(),
        );
        device.destroy_offscreen_target(released);

        let foreign = color(&other);
        for encoder in [
            device.create_render_encoder(&foreign),
            device.create_render_encoder_with_depth(&foreign, &depth, CLEAR),
        ] {
            assert_eq!(rejection(&device, &encoder), ContractError::DeviceMismatch);
        }
        let one = "create_render_encoder";
        let two = "create_render_encoder_with_depth";
        for (encoder, op, cause) in [
            (
                device.create_render_encoder(&released_copy),
                one,
                "unknown color render target",
            ),
            (
                device.create_render_encoder(&depth),
                one,
                "the color render target is a depth target",
            ),
            (
                device.create_render_encoder_with_depth(&paired, &single, CLEAR),
                two,
                "the depth render target is not a depth target",
            ),
            (
                device.create_render_encoder_with_depth(&paired, &taller, CLEAR),
                two,
                "the color and depth render targets differ in size",
            ),
            (
                device.create_render_encoder_with_depth(&paired, &out_of_range, CLEAR),
                two,
                "the depth clear value is outside 0 to 1",
            ),
        ] {
            assert_eq!(
                rejection(&device, &encoder),
                ContractError::InvalidArgument(format!("{op}: {cause}"))
            );
        }
        assert!(device.renders.lock().map.is_empty());
        // 拒んだ後も続けて作れて、識別子は飛ばない。
        let kept = device.create_render_encoder(&single);
        assert_eq!(kept.__backend_id(), 1);

        device.renders.lock().last_id = u64::MAX;
        assert_eq!(
            rejection(&device, &device.create_render_encoder(&single)),
            ContractError::BackendFailure {
                op: one,
                backend: BACKEND,
                detail: "render encoder ids are exhausted".into(),
            }
        );
        assert_eq!(device.renders.lock().map.len(), 1);
    }

    /// 記録先は描画先の寿命を延ばさない。記録先を残したまま描画先と device を破棄でき、投入に渡した記録先は表に残らない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn an_open_encoder_does_not_keep_its_target() {
        let device = open();
        let target = color(&device);
        let recorded = RecordedTarget::of(&target);
        let encoder = device.create_render_encoder(&target);
        device.destroy_offscreen_target(target);
        let find = |t: RecordedTarget| device.lock().targets.facts(t.generation, t.id);
        assert_eq!(find(recorded), None);
        assert_eq!(record(&device, &encoder).map(|r| r.color), Some(recorded));
        assert_eq!(
            device.submit_render(encoder, &[]).err(),
            Some(super::super::unsupported("submit_render"))
        );
        assert!(device.renders.lock().map.is_empty());
        let left = device.create_render_encoder(&color(&device));
        assert_eq!(left.__backend_rejected(), None);
        drop(device);
        drop(left);
    }

    #[cfg(feature = "fault-injection")]
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn after_a_simulated_loss_both_entry_points_hold_device_lost() {
        use fandhe_silicon_core::device::Device;
        use fandhe_silicon_core::error::DeviceLostReason;
        use fandhe_silicon_core::fault::{HookFault, inject};

        let device = open();
        let (paired, depth) = pair(&device, 32, 1.0);
        assert_eq!(
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown)
            ),
            Ok(())
        );
        let lost = ContractError::DeviceLost {
            generation: device.generation(),
        };
        for encoder in [
            device.create_render_encoder(&paired),
            device.create_render_encoder_with_depth(&paired, &depth, CLEAR),
        ] {
            assert_eq!(rejection(&device, &encoder), lost);
            assert_eq!(encoder.__backend_generation(), device.generation());
        }
        assert!(device.renders.lock().map.is_empty());
    }
}
