//! Vulkan の描画先からバッファへの写し（TASK-603 のポインタ。説明は `docs/vulkan-target-copy.md`）。
//!
//! 記録の時点の照らし、投入の時の準備（描画先の照らし直し・0 で埋める描画先・中間のバッファ）、命令の列、描画先に中身があるかの
//! 記録を持つ。単体試験のほかのビルドでは、記録の照らしの前に門が拒む。

use std::collections::BTreeSet;

use ash::vk;
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::execution::CommandEncoder;
use fandhe_silicon_core::graphics::{
    AttachmentAspect, AttachmentContentUse, AttachmentContents, AttachmentResource,
    AttachmentShape, AttachmentSubresource, PixelFormat, offscreen_target_bytes,
    pixel_format_bytes, validate_copy_target_to_buffer,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, UsageRole};
use fandhe_silicon_core::render_target::RenderTargetHandle;
use fandhe_silicon_core::texture::{TextureDimension, TextureExtent};
use fandhe_silicon_core::texture_format::TextureFormat;

use super::graphics::color_format;
use super::render_encoder::{RecordedTarget, TargetFacts, unknown};
use super::render_submit::TargetView;
use super::{
    BACKEND, Buffers, GroupState, QueueState, RawBuffer, RecordedBuffer, TransferCommand,
    TransferJob, TransferOperand, TransferRecord, VulkanDevice, check_transfer_operand,
    check_transfer_usage, destroy_raw_buffer, readback, unsupported,
};

/// 失敗の値に載せる操作の名前。
const OP: &str = "copy_target_to_buffer";

/// 描画先からバッファへの写しを記録するか。この crate の単体試験のビルドだけが真。
const TARGET_COPY_ENABLED: bool = cfg!(test);

/// `vk::Format` の値から、描画先の色の形式を引く。色の描画先が使わない値は `None`。
fn pixel_format_of(format: i32) -> Option<PixelFormat> {
    [
        PixelFormat::Rgba8Unorm,
        PixelFormat::Bgra8Unorm,
        PixelFormat::Rgba32Float,
    ]
    .into_iter()
    .find(|&pixel| color_format(pixel).map(vk::Format::as_raw) == Some(format))
}

/// 記録した、描画先からバッファへの写し 1 件。描画先もバッファも寿命を延ばさないので、投入の時に表をもう一度引く。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TargetCopyRecord {
    pub(super) target: RecordedTarget,
    pub(super) dst: RecordedBuffer,
    pub(super) dst_offset: u64,
    /// 書くバイト数。幅 × 高さ × 1 画素のバイト数。
    pub(super) byte_len: u64,
    bytes_per_pixel: u32,
}

impl TargetCopyRecord {
    /// 中間のバッファを経るか。
    ///
    /// `vkCmdCopyImageToBuffer` の `bufferOffset` は 1 画素のバイト数の倍数でなければならない
    /// （VUID-vkCmdCopyImageToBuffer-srcImage-07975）。行は間を空けずに並べるので、幅の条件は無い。
    pub(super) fn staged(&self) -> bool {
        !self
            .dst_offset
            .is_multiple_of(u64::from(self.bytes_per_pixel))
    }
}

/// `copy_target_to_buffer` の記録の時点の照らし。device に触らない。
///
/// 照らす順は、device（描画先 → `dst`）・記録先・描画先の表・`dst` の世代と表と大きさ・色の描画先であること・`dst` の用途
/// （`UPLOAD`）・範囲。先に当たった拒否の後の閉包は呼ばない。`dst_offset` の整列は拒まない（`TargetCopyRecord::staged`）。
pub(super) fn check_target_copy_record(
    own_device_id: u64,
    (target_device_id, target): (u64, RecordedTarget),
    dst: TransferOperand,
    dst_offset: u64,
    encoder_open: impl FnOnce() -> Result<(), ContractError>,
    find_target: impl FnOnce(RecordedTarget) -> Option<TargetFacts>,
) -> Result<TargetCopyRecord, ContractError> {
    if target_device_id != own_device_id || !dst.same_device {
        return Err(ContractError::DeviceMismatch);
    }
    encoder_open()?;
    let facts = find_target(target).ok_or_else(|| unknown(OP, "RenderTargetHandle"))?;
    let entry = check_transfer_operand(dst)?;
    let format = pixel_format_of(facts.format).ok_or_else(|| {
        ContractError::InvalidArgument(format!("{OP}: the render target is a depth target"))
    })?;
    check_transfer_usage(OP, entry.usage, UsageRole::CopyTargetToBufferDestination)?;
    let (width, height) = (facts.width, facts.height);
    validate_copy_target_to_buffer(width, height, format, dst_offset, entry.allocation_len)?;
    let bytes_per_pixel = pixel_format_bytes(format);
    Ok(TargetCopyRecord {
        target,
        dst: RecordedBuffer {
            buffer_id: entry.buffer_id,
            generation: entry.generation,
        },
        dst_offset,
        byte_len: offscreen_target_bytes(width, height, bytes_per_pixel)?,
        bytes_per_pixel,
    })
}

/// 投入の時に決めた、写し 1 件の元と中間のバッファ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TargetCopySource {
    pub(super) target: TargetView,
    /// 中間のバッファの識別子。直接写すなら `None`。
    pub(super) staging: Option<u64>,
}

/// 写し 1 件の命令の列。device に触らない。
///
/// 直接の写しは、転送どうしのバリアと image からの写しの 2 命令。中間のバッファを経る写しは、その先頭へ写し、もう 1 つのバリアの後に
/// `dst` へバッファ間で写す（`vkCmdCopyBuffer` の offset と長さに整列の条件は無い）。`source` の無い件は `BackendFailure`。
/// `resolve` は識別子から native のバッファを引く。
pub(super) fn target_copy_commands<B: Copy>(
    record: &TargetCopyRecord,
    source: Option<TargetCopySource>,
    resolve: impl Fn(u64) -> Result<B, ContractError>,
) -> Result<Vec<TransferCommand<B>>, ContractError> {
    let TargetCopySource { target, staging } =
        source.ok_or_else(|| ContractError::BackendFailure {
            op: "submit",
            backend: BACKEND,
            detail: "target copy source is not resolved".into(),
        })?;
    let dst = resolve(record.dst.buffer_id)?;
    let dst_offset = record.dst_offset;
    let Some(staging) = staging else {
        return Ok(vec![
            TransferCommand::TransferBarrier,
            TransferCommand::CopyTarget {
                target,
                dst,
                dst_offset,
            },
        ]);
    };
    let staging = resolve(staging)?;
    Ok(vec![
        TransferCommand::TransferBarrier,
        TransferCommand::CopyTarget {
            target,
            dst: staging,
            dst_offset: 0,
        },
        TransferCommand::TransferBarrier,
        TransferCommand::Copy {
            src: staging,
            src_offset: 0,
            dst,
            dst_offset,
            size: record.byte_len,
        },
    ])
}

/// 色の描画先の全体を、`dst_offset` から行の間を空けずに並べる領域。行の長さと画像の高さの 0 は、写す範囲に詰めることを表す。
pub(super) fn copy_region(target: TargetView, dst_offset: u64) -> vk::BufferImageCopy {
    vk::BufferImageCopy {
        buffer_offset: dst_offset,
        buffer_row_length: 0,
        buffer_image_height: 0,
        image_subresource: vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        },
        image_offset: vk::Offset3D { x: 0, y: 0, z: 0 },
        image_extent: vk::Extent3D {
            width: target.width,
            height: target.height,
            depth: 1,
        },
    }
}

/// 投入 1 回の中間のバッファ。識別子は表のバッファと同じ列から払い出すので、重ならない。
///
/// 投入が通る前に落ちれば、どの投入も使っていないので、その場で全部破棄する。
struct StagingBuffers<'a> {
    device: Option<&'a ash::Device>,
    items: Vec<(u64, RawBuffer)>,
}

impl Drop for StagingBuffers<'_> {
    fn drop(&mut self) {
        if let Some(device) = self.device {
            for (_, raw) in self.items.drain(..) {
                destroy_raw_buffer(device, raw.buffer, Some(raw.memory));
            }
        }
    }
}

/// 投入 1 回の、描画先からの写しの準備。写しが無ければどの欄も空。
pub(super) struct TargetCopies<'a> {
    /// 写す描画先の識別子。
    copied: BTreeSet<u64>,
    /// 写す前に 0 で埋める描画先。
    fills: Vec<(u64, TargetView)>,
    staging: StagingBuffers<'a>,
}

impl TargetCopies<'_> {
    pub(super) fn fills(&self) -> &[(u64, TargetView)] {
        &self.fills
    }

    /// 中間のバッファの native の値。
    pub(super) fn staging_buffer(&self, id: u64) -> Option<vk::Buffer> {
        let (_, raw) = self.staging.items.iter().find(|(item, _)| *item == id)?;
        Some(raw.buffer)
    }

    /// 番号を払い出した後に、描画先へ番号を付け、中間のバッファを投入が終わるまで持つ列へ移す。投入と同じ錠の中で呼ぶ。
    /// 積まれていないと言えない失敗の投入でも呼ぶ。呼ばずに落とすと、中間のバッファがその場で破棄される。
    pub(super) fn commit(mut self, buffers: &mut Buffers, sequence: u64, state: &QueueState) {
        for id in &self.copied {
            buffers
                .targets
                .mark_submitted(*id, sequence, |used| state.submissions.is_unfinished(used));
        }
        for (id, _) in &self.fills {
            buffers.targets.mark_written(*id, sequence);
        }
        for (_, raw) in self.staging.items.drain(..) {
            buffers.staging.push(sequence, raw);
        }
    }
}

impl VulkanDevice {
    /// `copy_target_to_buffer` の本体。照らしを通れば、開いている記録先の列の末尾に足す。
    pub(super) fn record_target_copy(
        &self,
        encoder: &mut CommandEncoder,
        target: &RenderTargetHandle,
        dst: &BufferHandle,
        dst_offset: u64,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        if !TARGET_COPY_ENABLED {
            if target.__backend_device_id() != self.id {
                return Err(ContractError::DeviceMismatch);
            }
            return Err(unsupported(OP));
        }
        let record = {
            let buffers = self.lock();
            check_target_copy_record(
                self.id,
                (target.__backend_device_id(), RecordedTarget::of(target)),
                self.transfer_operand(&buffers, dst),
                dst_offset,
                || self.ensure_encoder_open(encoder),
                |target| buffers.targets.facts(target.generation, target.id),
            )
            // 読み戻しを待つ写し先は、記録の時点で断る。
            .and_then(|record| {
                readback::check_not_waiting(
                    &buffers.reads,
                    &buffers.blocking_reads,
                    [record.dst.buffer_id],
                )?;
                Ok(record)
            })?
        };
        self.record_transfer(encoder, Ok(Some(TransferRecord::TargetCopy(record))))
    }

    /// 投入の時に、描画先からの写しの件の `source` を埋め、0 で埋める描画先と中間のバッファをそろえる。
    ///
    /// 描画先が 1 つでも表に無ければ、中間のバッファを作る前に `InvalidArgument`。中間のバッファの確保の数は、バッファの確保と
    /// 同じ判定で照らす。バッファの表と投入済みの表の錠を握り、投入済みの表を回収した後に `issue_recorded` が呼ぶ。
    pub(super) fn prepare_target_copies(
        &self,
        buffers: &mut Buffers,
        state: &QueueState,
        jobs: &mut [Vec<TransferJob<'_>>],
    ) -> Result<TargetCopies<'_>, ContractError> {
        let mut copies = TargetCopies {
            copied: BTreeSet::new(),
            fills: Vec::new(),
            staging: StagingBuffers {
                device: self.native.device.as_ref(),
                items: Vec::new(),
            },
        };
        for job in jobs.iter_mut().flatten() {
            let TransferJob::TargetCopy { record, source } = job else {
                continue;
            };
            let RecordedTarget { id, generation } = record.target;
            let target = buffers.targets.view(generation, id).ok_or_else(|| {
                ContractError::InvalidArgument(
                    "a copied render target was destroyed before submit".into(),
                )
            })?;
            *source = Some(TargetCopySource {
                target,
                staging: None,
            });
            // 表に残る投入は、回収の後なので走っている途中として扱う。
            let state_of = |sequence| {
                state
                    .submissions
                    .state_of(sequence, |_| GroupState::Pending)
            };
            if copies.copied.insert(id) && buffers.targets.needs_fill(id, state_of)? {
                copies.fills.push((id, target));
            }
        }
        for job in jobs.iter_mut().flatten() {
            if let TransferJob::TargetCopy {
                record,
                source: Some(source),
            } = job
                && record.staged()
            {
                let made = copies.staging.items.len();
                let (id, raw) = self.create_staging_buffer(buffers, made, record.byte_len)?;
                copies.staging.items.push((id, raw));
                source.staging = Some(id);
            }
        }
        Ok(copies)
    }

    /// 中間のバッファを 1 つ作る。`made` は、この投入で作り終えた数。
    fn create_staging_buffer(
        &self,
        buffers: &mut Buffers,
        made: usize,
        byte_len: u64,
    ) -> Result<(u64, RawBuffer), ContractError> {
        let exhausted = ContractError::AllocationFailed {
            requested_bytes: byte_len,
        };
        let id = buffers.next_id.checked_add(1).ok_or(exhausted.clone())?;
        if !self.admit_native_allocation(buffers, made) {
            return Err(exhausted);
        }
        // 長さは `dst` の長さ以下なので、`allocate` が照らした上限に収まる。
        let raw = self.create_raw_buffer(byte_len, BufferUsage::UPLOAD)?;
        buffers.next_id = id;
        Ok((id, raw))
    }
}

/// 色の描画先 1 つに中身があるかと、全体を最後に書いた投入。
///
/// 記録の時点では変えない。投入の番号を払い出したのと同じ錠の中で `written` を呼ぶので、記録した順ではなく投入した順で決まる。
pub(super) struct TargetContents {
    /// この描画先の面だけを登録した台帳。
    ledger: AttachmentContents,
    face: AttachmentSubresource,
    /// 描画先の全体を最後に書いた投入の通し番号。
    written_by: Option<u64>,
}

impl TargetContents {
    /// 中身の無い描画先。`format` は `vk::Format` の値。深度の描画先は、投入が結果を捨て、写しも拒むので `None`。
    pub(super) fn new(format: i32, width: u32, height: u32) -> Result<Option<Self>, ContractError> {
        let Some(format) = pixel_format_of(format) else {
            return Ok(None);
        };
        // 台帳が持つ画像は 1 つだけなので、鍵の番号は描画先の識別子によらず 0。
        let resource = AttachmentResource::RenderTargetColor(0);
        let size = TextureExtent {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let shape =
            AttachmentShape::new(TextureFormat::from(format), TextureDimension::D2, size, 1);
        let mut ledger = AttachmentContents::new();
        ledger.register(resource, shape)?;
        Ok(Some(Self {
            ledger,
            face: AttachmentSubresource::new(resource, AttachmentAspect::Color, 0, 0),
            written_by: None,
        }))
    }

    /// 投入が描画先を読む前に、0 で埋めるか。状態は変えない。
    ///
    /// 書いた投入が無いか、最後に書いた投入が完了でも走っている途中でもなければ埋める。
    pub(super) fn needs_fill(
        &mut self,
        state_of: impl FnOnce(u64) -> CompletionState,
    ) -> Result<bool, ContractError> {
        let mut uses = Vec::with_capacity(2);
        if let Some(sequence) = self.written_by
            && !matches!(
                state_of(sequence),
                CompletionState::Complete | CompletionState::Pending
            )
        {
            uses.push(AttachmentContentUse::Discard(self.face));
        }
        uses.push(AttachmentContentUse::Read(self.face));
        Ok(!self.ledger.plan(&uses)?.fills().is_empty())
    }

    #[cfg(test)]
    pub(super) fn written_by(&self) -> Option<u64> {
        self.written_by
    }

    /// 描画先の全体を書く投入の番号を払い出した後に呼ぶ。
    pub(super) fn written(&mut self, sequence: u64) {
        // 面は `new` が登録しているので、`plan` は失敗しない。
        if let Ok(planned) = self
            .ledger
            .plan(&[AttachmentContentUse::WriteAll(self.face)])
        {
            planned.commit();
            self.written_by = Some(sequence);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use ash::vk::Handle;

    use super::super::{TransferEntry, command_plan, plan_transfers};
    use super::*;

    const DEVICE: u64 = 7;
    const TARGET: RecordedTarget = RecordedTarget {
        id: 3,
        generation: 11,
    };

    fn facts(format: vk::Format, width: u32, height: u32) -> TargetFacts {
        TargetFacts {
            format: format.as_raw(),
            width,
            height,
            depth: None,
        }
    }

    /// 照らしに渡す事実。`passing` は全部の段を通る。
    struct Case {
        target_device: u64,
        dst: TransferOperand,
        dst_offset: u64,
        open: bool,
        facts: Option<TargetFacts>,
    }

    /// 4 × 2 の `Rgba8Unorm`（32 バイト）を、ちょうどの長さのバッファへ写す。
    fn passing() -> Case {
        Case {
            target_device: DEVICE,
            dst: TransferOperand {
                same_device: true,
                generation_current: true,
                entry: Some(TransferEntry {
                    buffer_id: 5,
                    generation: 11,
                    issued_matches: true,
                    size_matches: true,
                    usage: BufferUsage::UPLOAD,
                    allocation_len: 32,
                }),
            },
            dst_offset: 0,
            open: true,
            facts: Some(facts(vk::Format::R8G8B8A8_UNORM, 4, 2)),
        }
    }

    /// 照らしの結果と、呼んだ閉包の並び。
    fn run(case: &Case) -> (Result<TargetCopyRecord, ContractError>, Vec<&'static str>) {
        let calls = RefCell::new(Vec::new());
        let result = check_target_copy_record(
            DEVICE,
            (case.target_device, TARGET),
            case.dst,
            case.dst_offset,
            || {
                calls.borrow_mut().push("encoder");
                if case.open {
                    Ok(())
                } else {
                    Err(ContractError::InvalidArgument("closed".into()))
                }
            },
            |target| {
                calls.borrow_mut().push("target");
                assert_eq!(target, TARGET);
                case.facts
            },
        );
        (result, calls.into_inner())
    }

    #[test]
    fn an_accepted_copy_records_the_facts_of_the_tables() {
        let (record, calls) = run(&passing());
        assert_eq!(
            record,
            Ok(TargetCopyRecord {
                target: TARGET,
                dst: RecordedBuffer {
                    buffer_id: 5,
                    generation: 11,
                },
                dst_offset: 0,
                byte_len: 32,
                bytes_per_pixel: 4,
            })
        );
        assert_eq!(calls, ["encoder", "target"]);
    }

    /// 段を後ろから 1 つずつ壊して重ねる。いつも、いちばん前の壊れた段の値が返る。
    #[test]
    fn the_first_failing_stage_wins() {
        fn entry(case: &mut Case) -> &mut TransferEntry {
            case.dst.entry.as_mut().expect("entry")
        }
        type Break = fn(&mut Case);
        let stages: [(Break, &str, &[&str]); 9] = [
            (
                |case| case.dst_offset = 1,
                "copy_target_to_buffer: ",
                &["encoder", "target"],
            ),
            (
                |case| entry(case).usage = BufferUsage::STORAGE | BufferUsage::DOWNLOAD,
                "copy-target-to-buffer-destination",
                &["encoder", "target"],
            ),
            (
                |case| case.facts = Some(facts(vk::Format::D32_SFLOAT, 4, 2)),
                "depth target",
                &["encoder", "target"],
            ),
            (
                |case| entry(case).size_matches = false,
                "size does not match",
                &["encoder", "target"],
            ),
            (
                |case| entry(case).issued_matches = false,
                "unknown buffer handle",
                &["encoder", "target"],
            ),
            (
                |case| case.dst.generation_current = false,
                "generation does not match",
                &["encoder", "target"],
            ),
            (
                |case| case.facts = None,
                "RenderTargetHandle",
                &["encoder", "target"],
            ),
            (|case| case.open = false, "closed", &["encoder"]),
            (|case| case.dst.same_device = false, "", &[]),
        ];
        let mut case = passing();
        for (index, (break_stage, needle, expected_calls)) in stages.into_iter().enumerate() {
            break_stage(&mut case);
            let (result, calls) = run(&case);
            assert_eq!(calls, expected_calls, "stage {index}");
            match result {
                Err(ContractError::InvalidArgument(message)) if !needle.is_empty() => {
                    assert!(message.contains(needle), "stage {index}: {message}");
                }
                Err(ContractError::DeviceMismatch) if needle.is_empty() => {}
                other => panic!("stage {index}: {other:?}"),
            }
        }
        let foreign_target = Case {
            target_device: DEVICE + 1,
            ..passing()
        };
        assert_eq!(
            run(&foreign_target),
            (Err(ContractError::DeviceMismatch), Vec::new())
        );
    }

    /// 範囲は `dst_offset` から数え、整列によらずちょうどの長さを通す。中間のバッファを経るのは、`dst_offset` が 1 画素の
    /// バイト数の倍数でないときだけ。
    #[test]
    fn the_range_and_the_detour_depend_on_the_offset_and_the_pixel_size() {
        for (format, pixel) in [
            (vk::Format::R8G8B8A8_UNORM, 4_u64),
            (vk::Format::B8G8R8A8_UNORM, 4),
            (vk::Format::R32G32B32A32_SFLOAT, 16),
        ] {
            for width in [1_u32, 5, 61, 64] {
                for (dst_offset, detour_4, detour_16) in [
                    (0_u64, false, false),
                    (1, true, true),
                    (2, true, true),
                    (3, true, true),
                    (4, false, true),
                    (8, false, true),
                    (12, false, true),
                    (16, false, false),
                    (252, false, true),
                    (256, false, false),
                    (257, true, true),
                ] {
                    let need = u64::from(width) * 3 * pixel;
                    let mut case = passing();
                    case.facts = Some(facts(format, width, 3));
                    case.dst_offset = dst_offset;
                    let mut set_len = |len: u64| {
                        let entry = case.dst.entry.as_mut().expect("entry");
                        entry.allocation_len = len;
                        run(&case).0
                    };
                    let record = set_len(dst_offset + need).expect("the exact length");
                    assert_eq!(record.byte_len, need);
                    assert_eq!(
                        record.staged(),
                        if pixel == 4 { detour_4 } else { detour_16 },
                        "{} at {dst_offset}",
                        format.as_raw()
                    );
                    assert!(matches!(
                        set_len(dst_offset + need - 1),
                        Err(ContractError::InvalidArgument(_))
                    ));
                }
            }
        }
        let overflow = Case {
            dst_offset: u64::MAX,
            ..passing()
        };
        assert!(matches!(
            run(&overflow).0,
            Err(ContractError::InvalidArgument(_))
        ));
    }

    /// 4 × 2 の `Rgba8Unorm` の描画先から、識別子 5 のバッファの `dst_offset` への写し。
    fn copy_to(dst_offset: u64) -> TargetCopyRecord {
        let mut case = passing();
        case.dst_offset = dst_offset;
        case.dst.entry.as_mut().expect("entry").allocation_len = 64;
        run(&case).0.expect("record")
    }

    const VIEW: TargetView = TargetView {
        image: vk::Image::null(),
        view: vk::ImageView::null(),
        width: 4,
        height: 2,
    };

    /// 直接の写しと中間のバッファを経る写しの命令の列。隣の写しとはまとめず、どの写しの前にもバリアを置く。
    #[test]
    fn copies_become_direct_or_staged_commands_with_a_barrier_before_each_step() {
        use TransferCommand::{Copy, CopyTarget, HostBarrier, TransferBarrier};
        let groups = [vec![
            TransferRecord::TargetCopy(copy_to(8)),
            TransferRecord::TargetCopy(copy_to(9)),
        ]];
        let mut jobs = plan_transfers(&groups, |id| (id == 5).then_some((11, 64)), 11)
            .expect("plan_transfers");
        let plan = |jobs: &[Vec<TransferJob<'_>>]| command_plan(&jobs[0], Some, |_| None);
        assert!(matches!(
            plan(&jobs),
            Err(ContractError::BackendFailure { .. })
        ));
        for (job, id) in jobs[0].iter_mut().zip([None, Some(90)]) {
            assert_eq!(job.buffer_ids(), [5]);
            if let TransferJob::TargetCopy { source, .. } = job {
                *source = Some(TargetCopySource {
                    target: VIEW,
                    staging: id,
                });
            }
        }
        let image = |dst, dst_offset| CopyTarget {
            target: VIEW,
            dst,
            dst_offset,
        };
        assert_eq!(
            plan(&jobs),
            Ok(vec![
                TransferBarrier,
                image(5, 8),
                TransferBarrier,
                image(90, 0),
                TransferBarrier,
                Copy {
                    src: 90,
                    src_offset: 0,
                    dst: 5,
                    dst_offset: 9,
                    size: 32,
                },
                HostBarrier,
            ])
        );
    }

    /// 投入の時に、解放した `dst` と、世代の違う `dst` と、短くなった `dst` を拒む。
    #[test]
    fn a_freed_destination_is_rejected_at_the_submission() {
        let groups = [vec![TransferRecord::TargetCopy(copy_to(8))]];
        for (entry, generation, needle) in [
            (None, 11, "freed before submit"),
            (Some((12, 64)), 11, "freed before submit"),
            (Some((11, 64)), 12, "freed before submit"),
            (Some((11, 39)), 11, "exceeds the buffer"),
        ] {
            match plan_transfers(&groups, |_| entry, generation) {
                Err(ContractError::InvalidArgument(message)) => {
                    assert!(message.contains(needle), "{message}");
                }
                other => panic!("{other:?}"),
            }
        }
        assert!(plan_transfers(&groups, |_| Some((11, 40)), 11).is_ok());
    }

    /// 領域は image の全体で、行の間を空けない。
    #[test]
    fn the_region_covers_the_whole_target_without_row_padding() {
        let view = TargetView {
            image: vk::Image::from_raw(1),
            width: 5,
            height: 3,
            ..VIEW
        };
        let region = copy_region(view, 12);
        assert_eq!(region.buffer_offset, 12);
        assert_eq!(
            (region.buffer_row_length, region.buffer_image_height),
            (0, 0)
        );
        let layers = region.image_subresource;
        assert!(layers.aspect_mask == vk::ImageAspectFlags::COLOR);
        assert_eq!(
            (
                layers.mip_level,
                layers.base_array_layer,
                layers.layer_count
            ),
            (0, 0, 1)
        );
        let (offset, extent) = (region.image_offset, region.image_extent);
        assert_eq!((offset.x, offset.y, offset.z), (0, 0, 0));
        assert_eq!((extent.width, extent.height, extent.depth), (5, 3, 1));
    }

    /// 書いた投入が無い描画先と、最後に書いた投入が失敗した描画先は埋める。照らすのは最後に書いた投入だけ。
    #[test]
    fn a_target_is_filled_unless_its_last_writer_completed_or_is_running() {
        for format in [
            vk::Format::R8G8B8A8_UNORM,
            vk::Format::B8G8R8A8_UNORM,
            vk::Format::R32G32B32A32_SFLOAT,
        ] {
            let mut contents = TargetContents::new(format.as_raw(), 4, 2)
                .expect("register")
                .expect("a color target");
            for _ in 0..2 {
                assert_eq!(contents.needs_fill(|_| panic!("no writer")), Ok(true));
            }
            for writer in [9, 12] {
                contents.written(writer);
                for (state, fills) in [
                    (CompletionState::Lost, true),
                    (CompletionState::Pending, false),
                    (CompletionState::Complete, false),
                ] {
                    let state_of = |sequence| {
                        assert_eq!(sequence, writer);
                        state
                    };
                    assert_eq!(contents.needs_fill(state_of), Ok(fills), "{state:?}");
                }
            }
        }
        let depth = TargetContents::new(vk::Format::D32_SFLOAT.as_raw(), 4, 2);
        assert!(matches!(depth, Ok(None)));
    }
}

/// 本物の device で写しを投入し、写した画素を読む試験。`--ignored` を付けたときだけ走る。
///
/// 固定のフラグメントシェーダーは、覆った画素を `PAINTED` で塗る。
#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
mod device_tests {
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::error::DeviceLostReason;
    use fandhe_silicon_core::execution::{
        CommandQueue, ConstantBinding, PipelineHandle, SubmitToken,
    };
    use fandhe_silicon_core::fault::{HookFault, inject};
    use fandhe_silicon_core::graphics::{
        CompareFunction, DepthConfig, DepthFormat, GraphicsOps, RenderEncoder,
    };
    use fandhe_silicon_core::memory::MemoryOps;

    use super::super::compute::dispatch_device_tests::{increment, record_increment};
    use super::super::open_device;
    use super::super::render_pipeline::render_pipeline_device_tests::{
        admitted_render, admitted_render_with_slots,
    };
    use super::*;

    const RGBA8: PixelFormat = PixelFormat::Rgba8Unorm;
    /// 緑は 0.5 で、127 と 128 のどちらに丸めるかは device による。描いた画素は `assert_image` で比べる。
    const PAINTED: [u8; 4] = [255, 128, 64, 255];
    /// 消去の色と、`Rgba8Unorm` に残る値。
    const CLEAR: ([f32; 4], [u8; 4]) = ([0.2, 0.4, 0.6, 1.0], [51, 102, 153, 255]);
    /// 写しの範囲の外に残っていなければならない値。
    const GUARD: u8 = 0xA5;
    /// clip 空間の左上の半分（y は上向き）。深さは 0.25。
    const TOP_LEFT: [[f32; 4]; 3] = [
        [-1.0, 1.0, 0.25, 1.0],
        [1.0, 1.0, 0.25, 1.0],
        [-1.0, -1.0, 0.25, 1.0],
    ];

    fn open() -> VulkanDevice {
        open_device(&DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::Graphics,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("open_device")
    }

    /// 色と深度の描画先の組。深度は、消去の色を渡す入口を使うために添える。
    struct Pair {
        color: RenderTargetHandle,
        depth: RenderTargetHandle,
    }

    fn pair(d: &VulkanDevice, width: u32, height: u32, format: PixelFormat) -> Pair {
        let config = depth_config(1.0, CompareFunction::Less);
        let (color, depth) = d
            .create_offscreen_target_with_depth(width, height, format, config)
            .expect("create_offscreen_target_with_depth");
        Pair { color, depth }
    }

    fn color(d: &VulkanDevice, width: u32, height: u32) -> RenderTargetHandle {
        d.create_offscreen_target(width, height, RGBA8)
            .expect("create_offscreen_target")
    }

    /// 全バイトが `GUARD` の、写し先になるバッファ。
    fn guarded(d: &VulkanDevice, len: u64) -> BufferHandle {
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let buffer = d.allocate(len, usage).expect("allocate");
        assert_eq!(d.upload(&buffer, 0, &vec![GUARD; len as usize]), Ok(()));
        buffer
    }

    fn vertices(d: &VulkanDevice, positions: &[[f32; 4]]) -> BufferHandle {
        let bytes: Vec<u8> = positions
            .iter()
            .flatten()
            .flat_map(|value| value.to_ne_bytes())
            .collect();
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD;
        let buffer = d.allocate(bytes.len() as u64, usage).expect("allocate");
        assert_eq!(d.upload(&buffer, 0, &bytes), Ok(()));
        buffer
    }

    fn wait(d: &VulkanDevice, token: SubmitToken) {
        assert_eq!(
            d.wait_blocking(token, Some(Duration::from_secs(60))),
            Ok(())
        );
    }

    fn read(d: &VulkanDevice, buffer: &BufferHandle) -> Vec<u8> {
        d.download_blocking(buffer, 0, buffer.size())
            .expect("download_blocking")
    }

    fn submit_render(d: &VulkanDevice, encoder: RenderEncoder) -> SubmitToken {
        d.submit_render(encoder, &[]).expect("submit_render")
    }

    /// `target` を `CLEAR` で消去し、左上の半分を塗る投入。
    fn paint(d: &VulkanDevice, target: &Pair) -> SubmitToken {
        let pipeline = admitted_render(d, true, Some(DepthFormat::Depth32Float));
        let buffer = vertices(d, &TOP_LEFT);
        let mut encoder = clear_pass(d, target, CLEAR.0);
        assert_eq!(d.draw(&mut encoder, &pipeline, &buffer, 3), Ok(()));
        submit_render(d, encoder)
    }

    /// 全体を `clear` で消去する記録先。
    fn clear_pass(d: &VulkanDevice, target: &Pair, clear: [f32; 4]) -> RenderEncoder {
        d.create_render_encoder_with_depth(&target.color, &target.depth, clear)
    }

    /// `target` の写しだけを記録して投入する。
    fn submit_copy(
        d: &VulkanDevice,
        target: &RenderTargetHandle,
        dst: &BufferHandle,
        dst_offset: u64,
    ) -> SubmitToken {
        let mut encoder = d.create_encoder();
        assert_eq!(
            d.copy_target_to_buffer(&mut encoder, target, dst, dst_offset),
            Ok(())
        );
        d.submit(encoder, &[]).expect("submit")
    }

    /// `target` を新しいバッファへ写し、画素を返す。
    fn pixels(d: &VulkanDevice, target: &RenderTargetHandle, len: u64) -> Vec<u8> {
        let dst = guarded(d, len);
        wait(d, submit_copy(d, target, &dst, 0));
        read(d, &dst)
    }

    /// 左上の半分に画素の中心が入るか。ここで使う大きさでは、中心が辺に乗る画素は無い。
    fn top_left(x: u32, y: u32, width: u32, height: u32) -> bool {
        let (x, y) = (u64::from(2 * x + 1), u64::from(2 * y + 1));
        let (width, height) = (u64::from(width), u64::from(height));
        x * height + y * width < 2 * width * height
    }

    /// 行の間を空けない画素の列。`painted` が真の画素は `PAINTED`、ほかは `rest`。
    fn image(
        width: u32,
        height: u32,
        rest: [u8; 4],
        painted: impl Fn(u32, u32) -> bool,
    ) -> Vec<u8> {
        (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| if painted(x, y) { PAINTED } else { rest })
            .collect()
    }

    fn painted_image(width: u32, height: u32) -> Vec<u8> {
        image(width, height, CLEAR.1, |x, y| top_left(x, y, width, height))
    }

    /// 描いた画素を比べる。どの成分も差は 1 まで。
    fn assert_image(actual: &[u8], expected: &[u8], name: &str) {
        assert_eq!(actual.len(), expected.len(), "{name}");
        let worst = actual
            .iter()
            .zip(expected)
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        assert!(worst <= Some(1), "{name}: {worst:?}");
    }

    /// 投入した数。
    fn issued(d: &VulkanDevice) -> u64 {
        d.lock_submit().submissions.next_sequence - 1
    }

    /// 遅らせている中間のバッファの数。
    fn staging(d: &VulkanDevice) -> usize {
        d.lock().staging.len()
    }

    fn assert_invalid(result: Result<(), ContractError>, needle: &str) {
        match result {
            Err(ContractError::InvalidArgument(message)) => {
                assert!(message.contains(needle), "{message}");
            }
            other => panic!("{needle}: {other:?}"),
        }
    }

    /// 記録だけでは何も投入せず、バッファも変わらない。投入の完了の後に、描いた画素が全部入る。
    // CMD-64
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_copy_takes_effect_only_after_its_submission_completes() {
        let d = open();
        let (width, height) = (1280, 720);
        let target = pair(&d, width, height, RGBA8);
        paint(&d, &target);
        let dst = guarded(&d, u64::from(width * height * 4));
        let mut encoder = d.create_encoder();
        assert_eq!(
            d.copy_target_to_buffer(&mut encoder, &target.color, &dst, 0),
            Ok(())
        );
        assert_eq!(issued(&d), 1);
        assert!(read(&d, &dst).iter().all(|byte| *byte == GUARD));
        let token = d.submit(encoder, &[]).expect("submit");
        assert_eq!((token.sequence, issued(&d)), (2, 2));
        wait(&d, token);
        assert_image(&read(&d, &dst), &painted_image(width, height), "drawn");
    }

    /// どの offset・幅・形式でも、`dst_offset` から画素の長さだけを書く。整列しない offset だけが中間のバッファを使う。
    // CMD-86
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn every_offset_width_and_format_writes_exactly_the_pixels() {
        let d = open();
        let clear = [0.25, 0.4, 0.75, 1.0];
        let float: Vec<u8> = clear.iter().flat_map(|v: &f32| v.to_ne_bytes()).collect();
        let formats = [
            (RGBA8, vec![64, 102, 191, 255]),
            (PixelFormat::Bgra8Unorm, vec![191, 102, 64, 255]),
            (PixelFormat::Rgba32Float, float),
        ];
        for (format, pixel) in &formats {
            for width in [5, 61, 64] {
                let height = 6;
                let target = pair(&d, width, height, *format);
                submit_render(&d, clear_pass(&d, &target, clear));
                let bytes = pixel.repeat((width * height) as usize);
                let len = bytes.len() as u64;
                for offset in [0, 256, 4, 16, 252, 1, 2, 3, 257] {
                    let dst = guarded(&d, offset + len + 7);
                    let before = d.lock().next_id;
                    let token = submit_copy(&d, &target.color, &dst, offset);
                    let made = d.lock().next_id - before;
                    let aligned = offset.is_multiple_of(pixel.len() as u64);
                    assert_eq!(made, u64::from(!aligned), "{format:?} {width} {offset}");
                    wait(&d, token);
                    let mut expected = vec![GUARD; offset as usize];
                    expected.extend(&bytes);
                    expected.extend([GUARD; 7]);
                    assert!(read(&d, &dst) == expected, "{format:?} {width} {offset}");
                }
            }
        }
        assert_eq!(staging(&d), 0);
    }

    /// 描いた画素を、直接の写しと中間のバッファを経る写しで読んで、同じ並びになる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn direct_and_staged_copies_agree_for_a_drawn_image() {
        let d = open();
        for (width, height) in [(5, 4), (61, 6), (64, 32)] {
            let target = pair(&d, width, height, RGBA8);
            paint(&d, &target);
            let expected = painted_image(width, height);
            let len = expected.len() as u64;
            let direct = pixels(&d, &target.color, len);
            assert_image(&direct, &expected, "direct");
            let dst = guarded(&d, len + 3);
            wait(&d, submit_copy(&d, &target.color, &dst, 3));
            assert!(read(&d, &dst)[3..] == direct);
        }
    }

    /// 書いた投入の無い描画先は 0。記録した順ではなく投入した順で決まり、投入ごとに今の画素が写る。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn an_unwritten_target_reads_zero_and_the_submission_order_decides() {
        let d = open();
        let target = pair(&d, 64, 32, RGBA8);
        let expected = painted_image(64, 32);
        let len = expected.len() as u64;
        let zero = vec![0; len as usize];
        let [first, second, third, last] = [(); 4].map(|()| guarded(&d, len));
        // 描画より前に記録し、描画の後に投入する。
        let mut late = d.create_encoder();
        assert_eq!(
            d.copy_target_to_buffer(&mut late, &target.color, &last, 0),
            Ok(())
        );
        // 1 つの投入の中の 2 件と、次の投入。0 で埋めるのは最初の投入だけ。
        let mut encoder = d.create_encoder();
        for dst in [&first, &second] {
            assert_eq!(
                d.copy_target_to_buffer(&mut encoder, &target.color, dst, 0),
                Ok(())
            );
        }
        d.submit(encoder, &[]).expect("submit");
        assert_eq!(
            d.lock().targets.written_by(target.color.__backend_id()),
            Some(1)
        );
        submit_copy(&d, &target.color, &third, 0);
        assert_eq!(
            d.lock().targets.written_by(target.color.__backend_id()),
            Some(1)
        );
        paint(&d, &target);
        let token = d.submit(late, &[]).expect("submit");
        // 後の描画は、先に投入した写しの画素を変えない。
        let after = submit_render(&d, clear_pass(&d, &target, [1.0; 4]));
        wait(&d, token);
        for (name, dst) in [("first", &first), ("second", &second), ("third", &third)] {
            assert!(read(&d, dst) == zero, "{name}");
        }
        assert_image(&read(&d, &last), &expected, "last");
        wait(&d, after);
        assert!(pixels(&d, &target.color, len) == vec![255; len as usize]);
    }

    /// 最後に描いた投入の待ちが失敗した描画先は、写しの前に 0 で埋める。もう一度描けば、描いた画素になる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_target_whose_writer_failed_reads_zero() {
        let d = open();
        let target = pair(&d, 64, 32, RGBA8);
        let expected = painted_image(64, 32);
        let len = expected.len() as u64;
        let writer = paint(&d, &target);
        d.lock_submit().submissions.mark_wait_failure(
            writer.sequence,
            ContractError::BackendFailure {
                op: "wait_blocking",
                backend: BACKEND,
                detail: "simulated".into(),
            },
        );
        assert!(pixels(&d, &target.color, len) == vec![0; len as usize]);
        paint(&d, &target);
        assert_image(&pixels(&d, &target.color, len), &expected, "drawn again");
    }

    /// 実際に積んだ描画の投入がメモリ不足のほかの失敗を返したら、次の写しは 0 で埋め直し、前に描いた中身は残らない。もう一度
    /// 描けば、描いた画素になる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_target_whose_last_draw_was_refused_reads_zero() {
        let d = open();
        let target = pair(&d, 64, 32, RGBA8);
        let expected = painted_image(64, 32);
        let len = expected.len() as u64;
        paint(&d, &target);
        assert_image(&pixels(&d, &target.color, len), &expected, "drawn");
        let encoder = clear_pass(&d, &target, CLEAR.0);
        let inject = |code: Option<vk::Result>| {
            let mut table = d.injected_results.lock().expect("injected_results");
            table.clear();
            table.extend(code.map(|code| ("queue_submit_result", code)));
        };
        inject(Some(vk::Result::ERROR_UNKNOWN));
        let refused = d.submit_render(encoder, &[]).err();
        inject(None);
        assert!(
            matches!(
                refused,
                Some(ContractError::BackendFailure {
                    op: "queue_submit",
                    ..
                })
            ),
            "{refused:?}"
        );
        assert!(pixels(&d, &target.color, len) == vec![0; len as usize]);
        paint(&d, &target);
        assert_image(&pixels(&d, &target.color, len), &expected, "drawn again");
    }

    /// 1 つの記録先の中で、クリア・写し・dispatch・コピーは記録した順に効く。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn copies_run_in_order_with_other_transfers_and_dispatches() {
        let d = open();
        let target = pair(&d, 4, 2, RGBA8);
        submit_render(&d, clear_pass(&d, &target, CLEAR.0));
        let pixel = u32::from_ne_bytes(CLEAR.1);
        let words = |values: [u32; 8]| values.map(u32::to_ne_bytes).concat();
        let kernel = increment(&d);
        let [a, b, c] = [(); 3].map(|()| guarded(&d, 32));
        let mut encoder = d.create_encoder();
        // a = 画素、b = a + 1、c = b の後に、a を画素より後のクリアで消し、b 全体（オフセット 0）へ画素を写す。
        assert_eq!(d.clear_buffer(&mut encoder, &a, 0, 32), Ok(()));
        assert_eq!(
            d.copy_target_to_buffer(&mut encoder, &target.color, &a, 0),
            Ok(())
        );
        assert_eq!(
            record_increment(&d, &mut encoder, &kernel, [&a, &b], 8),
            Ok(())
        );
        assert_eq!(
            d.copy_buffer_to_buffer(&mut encoder, &b, 0, &c, 0, 32),
            Ok(())
        );
        assert_eq!(d.clear_buffer(&mut encoder, &a, 0, 32), Ok(()));
        assert_eq!(
            d.copy_target_to_buffer(&mut encoder, &target.color, &b, 0),
            Ok(())
        );
        // 後の投入の dispatch も、写しの結果を読む。
        let token = d.submit(encoder, &[]).expect("submit");
        let mut next = d.create_encoder();
        assert_eq!(
            record_increment(&d, &mut next, &kernel, [&b, &a], 8),
            Ok(())
        );
        let last = d.submit(next, &[]).expect("submit");
        wait(&d, token);
        wait(&d, last);
        assert_eq!(read(&d, &c), words([pixel + 1; 8]));
        assert_eq!(read(&d, &b), words([pixel; 8]));
        assert_eq!(read(&d, &a), words([pixel + 1; 8]));
    }

    /// 写したバッファを、次の投入の描画が頂点として読む。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_copied_buffer_can_feed_the_next_draw() {
        let d = open();
        let empty = color(&d, 2, 2);
        let pipeline = admitted_render(&d, true, Some(DepthFormat::Depth32Float));
        let buffer = guarded(&d, 48);
        let mut encoder = d.create_encoder();
        let mut sources = Vec::new();
        for (index, position) in TOP_LEFT.iter().enumerate() {
            let vertex = pair(&d, 1, 1, PixelFormat::Rgba32Float);
            submit_render(&d, clear_pass(&d, &vertex, *position));
            let offset = 16 * index as u64;
            assert_eq!(
                d.copy_target_to_buffer(&mut encoder, &vertex.color, &buffer, offset),
                Ok(())
            );
            sources.push(vertex);
        }
        d.submit(encoder, &[]).expect("submit");
        let target = pair(&d, 64, 32, RGBA8);
        let mut draw = clear_pass(&d, &target, CLEAR.0);
        assert_eq!(d.draw(&mut draw, &pipeline, &buffer, 3), Ok(()));
        submit_render(&d, draw);
        // 描画の後の写しが頂点バッファを上書きしても、描画は前の値を読む。
        submit_copy(&d, &empty, &buffer, 0);
        let drawn = pixels(&d, &target.color, 64 * 32 * 4);
        assert_image(&drawn, &painted_image(64, 32), "drawn");
    }

    /// 拒否は記録先を変えない。拒否の後の投入は、通った写しだけを行う。
    // CMD-86
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn rejected_copies_leave_the_encoder_unchanged() {
        let (d, other) = (open(), open());
        let Pair {
            color: target,
            depth,
        } = pair(&d, 4, 2, RGBA8);
        let foreign_target = color(&other, 4, 2);
        let (dst, foreign) = (guarded(&d, 40), guarded(&other, 40));
        let storage = d.allocate(40, BufferUsage::STORAGE).expect("allocate");
        let released = guarded(&d, 40);
        let freed = BufferHandle::__backend_new(
            released.__backend_generation(),
            released.__backend_id(),
            released.__backend_device_id(),
            released.size(),
            BufferUsage::UPLOAD,
        );
        d.free(released);
        let mut encoder = d.create_encoder();
        let mut copy = |target: &RenderTargetHandle, dst: &BufferHandle, offset| {
            let result = d.copy_target_to_buffer(&mut encoder, target, dst, offset);
            (result, format!("{encoder:?}"))
        };
        let (accepted, before) = copy(&target, &dst, 8);
        assert_eq!(accepted, Ok(()));
        for (target, dst) in [(&foreign_target, &freed), (&target, &foreign)] {
            let (result, after) = copy(target, dst, 0);
            assert_eq!(result, Err(ContractError::DeviceMismatch));
            assert_eq!(after, before);
        }
        for (target, dst, offset, needle) in [
            (&depth, &freed, 0, "unknown buffer handle"),
            (&depth, &storage, 0, "depth target"),
            (&target, &storage, 0, "copy-target-to-buffer-destination"),
            (&target, &dst, 9, "copy_target_to_buffer: "),
            (&target, &dst, u64::MAX, "copy_target_to_buffer: "),
        ] {
            let (result, after) = copy(target, dst, offset);
            assert_invalid(result, needle);
            assert_eq!(after, before);
        }
        let mut closed = other.create_encoder();
        assert_invalid(
            d.copy_target_to_buffer(&mut closed, &target, &dst, 0),
            "not open",
        );
        wait(&d, d.submit(encoder, &[]).expect("submit"));
        let mut expected = vec![GUARD; 8];
        expected.extend([0; 32]);
        assert_eq!(read(&d, &dst), expected);
    }

    /// 投入の前に破棄した描画先と解放した写し先は拒む。中間のバッファを残さず、番号を使わない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn resources_released_before_the_submission_are_rejected() {
        let d = open();
        let target = color(&d, 4, 2);
        let dst = guarded(&d, 40);
        let gone = color(&d, 4, 2);
        let mut encoder = d.create_encoder();
        assert_eq!(
            d.copy_target_to_buffer(&mut encoder, &target, &dst, 1),
            Ok(())
        );
        assert_eq!(
            d.copy_target_to_buffer(&mut encoder, &gone, &dst, 0),
            Ok(())
        );
        d.destroy_offscreen_target(gone);
        let before = d.lock().in_use_allocations();
        assert_invalid(
            d.submit(encoder, &[]).map(|_| ()),
            "a copied render target was destroyed before submit",
        );
        let freed = guarded(&d, 40);
        let mut encoder = d.create_encoder();
        assert_eq!(
            d.copy_target_to_buffer(&mut encoder, &target, &freed, 1),
            Ok(())
        );
        d.free(freed);
        assert_invalid(d.submit(encoder, &[]).map(|_| ()), "freed before submit");
        assert_eq!(d.lock().in_use_allocations(), before);
        assert_eq!(d.lock().targets.written_by(target.__backend_id()), None);
        let token = submit_copy(&d, &target, &dst, 1);
        assert_eq!(token.sequence, 1);
        wait(&d, token);
    }

    /// 門で止めた写しの描画先・写し先・中間のバッファは、手放しても、投入が終わるまで解放しない。中間のバッファは
    /// `pending_release_count` に数えず、使用中の確保の数に数える。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn resources_in_use_are_released_after_the_submission() {
        let d = open();
        let target = color(&d, 4, 2);
        let dst = guarded(&d, 40);
        let before = d.lock().in_use_allocations();
        assert_eq!(inject(d.fault_hooks(), HookFault::ArmGate), Ok(()));
        let token = submit_copy(&d, &target, &dst, 1);
        assert_eq!((staging(&d), d.pending_release_count()), (1, Some(0)));
        assert_eq!(d.lock().in_use_allocations(), before + 1);
        d.free(dst);
        d.destroy_offscreen_target(target);
        assert_eq!(d.pending_release_count(), Some(2));
        assert_eq!(d.poll(token), CompletionState::Pending);
        assert_eq!(
            (staging(&d), d.lock().in_use_allocations()),
            (1, before + 1)
        );
        assert_eq!(inject(d.fault_hooks(), HookFault::OpenGate), Ok(()));
        wait(&d, token);
        assert_eq!(d.poll(token), CompletionState::Complete);
        assert_eq!((staging(&d), d.pending_release_count()), (0, Some(0)));
        assert_eq!(d.lock().in_use_allocations(), 0);
    }

    /// 中間のバッファを持ったまま device を破棄しても、待ってから解放する。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn dropping_the_device_releases_a_staging_buffer_in_use() {
        let d = open();
        let target = color(&d, 1280, 720);
        let dst = guarded(&d, 1280 * 720 * 4 + 1);
        submit_copy(&d, &target, &dst, 1);
        assert_eq!(staging(&d), 1);
        drop(d);
    }

    /// 中間のバッファも `maxMemoryAllocationCount` に数える。足りなければ何も投入せず、作り終えた分も残さない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn staging_buffers_count_toward_the_allocation_limit() {
        let mut d = open();
        let target = color(&d, 4, 2);
        let dst = guarded(&d, 80);
        let in_use = d.lock().in_use_allocations();
        d.max_memory_allocation_count = u32::try_from(in_use + 1).expect("the limit");
        let mut encoder = d.create_encoder();
        for offset in [1, 41] {
            assert_eq!(
                d.copy_target_to_buffer(&mut encoder, &target, &dst, offset),
                Ok(())
            );
        }
        assert_eq!(
            d.submit(encoder, &[]).err(),
            Some(ContractError::AllocationFailed {
                requested_bytes: 32
            })
        );
        assert_eq!((staging(&d), d.lock().in_use_allocations()), (0, in_use));
        let marks = d.lock().targets.written_by(target.__backend_id());
        assert_eq!((issued(&d), marks), (0, None));
        wait(&d, submit_copy(&d, &target, &dst, 1));
    }

    /// 下位の投入の失敗は、描画先を書いたとも使ったとも覚えず、中間のバッファも残さない。`VK_ERROR_DEVICE_LOST` は `DeviceLost`。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_failed_queue_submit_marks_nothing() {
        let d = open();
        let target = color(&d, 4, 2);
        let dst = guarded(&d, 40);
        let fail = |code: Option<vk::Result>| {
            let mut table = d.injected_results.lock().expect("injected_results");
            table.clear();
            table.extend(code.map(|code| ("queue_submit", code)));
        };
        let attempt = || {
            let mut encoder = d.create_encoder();
            assert_eq!(
                d.copy_target_to_buffer(&mut encoder, &target, &dst, 1),
                Ok(())
            );
            d.submit(encoder, &[])
        };
        let id = target.__backend_id();
        fail(Some(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY));
        assert!(matches!(
            attempt(),
            Err(ContractError::BackendFailure {
                op: "queue_submit",
                ..
            })
        ));
        assert_eq!((staging(&d), issued(&d)), (0, 0));
        let marks = {
            let targets = &d.lock().targets;
            (targets.last_submission(id), targets.written_by(id))
        };
        assert_eq!(marks, (None, None));
        fail(None);
        let token = attempt().expect("submit");
        assert_eq!(token.sequence, 1);
        wait(&d, token);
        assert_eq!(read(&d, &dst)[1..33], [0; 32]);
        fail(Some(vk::Result::ERROR_DEVICE_LOST));
        let lost = attempt().err();
        let generation = d.current_generation();
        assert_eq!(lost, Some(ContractError::DeviceLost { generation }));
    }

    /// 実際に積んだ写しの投入が `VK_ERROR_DEVICE_LOST` を返したら、中間のバッファを破棄せずに持ち、描画先にも番号を付ける。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_lost_result_of_a_queued_copy_keeps_the_staging_buffer() {
        let d = open();
        let target = color(&d, 4, 2);
        let dst = guarded(&d, 40);
        let mut encoder = d.create_encoder();
        assert_eq!(
            d.copy_target_to_buffer(&mut encoder, &target, &dst, 1),
            Ok(())
        );
        d.injected_results
            .lock()
            .expect("injected_results")
            .insert("queue_submit_result", vk::Result::ERROR_DEVICE_LOST);
        let lost = d.submit(encoder, &[]).err();
        let generation = d.current_generation();
        assert_eq!(lost, Some(ContractError::DeviceLost { generation }));
        assert_eq!((staging(&d), issued(&d)), (1, 1));
        let last = d.lock().targets.last_submission(target.__backend_id());
        assert_eq!(last, Some(1));
        d.release_finished();
        assert_eq!(staging(&d), 1);
    }

    /// 模擬のロストの後は、引数を照らす前に `DeviceLost`。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn after_a_simulated_loss_a_copy_returns_device_lost() {
        let (d, other) = (open(), open());
        let target = color(&other, 4, 2);
        let dst = guarded(&d, 40);
        let mut encoder = d.create_encoder();
        let fault = HookFault::DeviceLost(DeviceLostReason::Unknown);
        assert_eq!(inject(d.fault_hooks(), fault), Ok(()));
        let generation = d.current_generation();
        assert_eq!(
            d.copy_target_to_buffer(&mut encoder, &target, &dst, 0),
            Err(ContractError::DeviceLost { generation })
        );
    }

    fn depth_config(clear_value: f32, compare: CompareFunction) -> DepthConfig {
        DepthConfig {
            format: DepthFormat::Depth32Float,
            clear_value,
            compare,
            write_enabled: true,
        }
    }

    /// `draw_ex` で `buffer` の 3 頂点を `matrix`（列優先）と描いた、深度つきの描画先の画素。
    fn draw_with_depth(
        d: &VulkanDevice,
        pipeline: &PipelineHandle,
        config: DepthConfig,
        buffer: &BufferHandle,
        matrix: [f32; 16],
    ) -> Vec<u8> {
        let bytes: Vec<u8> = matrix.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let constants = [ConstantBinding::new(1, &bytes)];
        draw_constants_with_depth(d, pipeline, config, buffer, &constants)
    }

    /// `draw_ex` で `buffer` の 3 頂点を `constants` と描いた、深度つきの描画先の画素。
    fn draw_constants_with_depth(
        d: &VulkanDevice,
        pipeline: &PipelineHandle,
        config: DepthConfig,
        buffer: &BufferHandle,
        constants: &[ConstantBinding<'_>],
    ) -> Vec<u8> {
        let (target, depth) = d
            .create_offscreen_target_with_depth(64, 32, RGBA8, config)
            .expect("create_offscreen_target_with_depth");
        let mut encoder = d.create_render_encoder_with_depth(&target, &depth, CLEAR.0);
        assert_eq!(
            d.draw_ex(&mut encoder, pipeline, buffer, 3, constants),
            Ok(())
        );
        submit_render(d, encoder);
        pixels(d, &target, 64 * 32 * 4)
    }

    const IDENTITY: [f32; 16] = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];

    /// 深度なしの入口は既定の色で消去し、定数なしの `draw` は頂点の位置をそのまま、y を上向きにして塗る。
    // REND-18
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn a_plain_draw_paints_the_covered_pixels_over_the_default_clear() {
        let d = open();
        let target = color(&d, 64, 32);
        let len = 64 * 32 * 4;
        submit_render(&d, d.create_render_encoder(&target));
        let default = [5, 5, 8, 255];
        let cleared = image(64, 32, default, |_, _| false);
        assert_image(&pixels(&d, &target, len), &cleared, "cleared");
        let pipeline = admitted_render(&d, true, None);
        let buffer = vertices(&d, &TOP_LEFT);
        let mut encoder = d.create_render_encoder(&target);
        assert_eq!(d.draw(&mut encoder, &pipeline, &buffer, 3), Ok(()));
        submit_render(&d, encoder);
        let expected = image(64, 32, default, |x, y| top_left(x, y, 64, 32));
        assert_image(&pixels(&d, &target, len), &expected, "drawn");
    }

    /// 深度つきの入口は渡した色で消去し、深度を設定の値で消去して、設定の比較で描く。
    // REND-14
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_depth_configuration_decides_which_draws_are_visible() {
        let d = open();
        let pipeline = admitted_render(&d, false, Some(DepthFormat::Depth32Float));
        let buffer = vertices(&d, &TOP_LEFT);
        let (visible, hidden) = (painted_image(64, 32), image(64, 32, CLEAR.1, |_, _| false));
        for (clear, compare, expected) in [
            (1.0, CompareFunction::Less, &visible),
            (0.125, CompareFunction::Less, &hidden),
            (0.125, CompareFunction::Greater, &visible),
            (1.0, CompareFunction::Greater, &hidden),
            (0.0, CompareFunction::Always, &visible),
            (1.0, CompareFunction::Never, &hidden),
        ] {
            let config = depth_config(clear, compare);
            let drawn = draw_with_depth(&d, &pipeline, config, &buffer, IDENTITY);
            assert_image(&drawn, expected, &format!("{clear} {compare:?}"));
        }
    }

    /// 頂点の定数の 64 バイトは、列優先の行列として位置に掛かる。
    // REND-20
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn the_vertex_constants_transform_the_positions() {
        let d = open();
        let pipeline = admitted_render(&d, false, Some(DepthFormat::Depth32Float));
        let buffer = vertices(&d, &TOP_LEFT);
        let config = depth_config(1.0, CompareFunction::Less);
        let mut mirrored = IDENTITY;
        mirrored[0] = -1.0;
        let mut shifted = IDENTITY;
        shifted[12] = 1.0;
        let draw = |matrix| draw_with_depth(&d, &pipeline, config, &buffer, matrix);
        // clip 空間の x を 1 だけ右へずらすと、画像では幅の半分だけ右へ動く。
        let right = |x, y| x >= 32 && top_left(x - 32, y, 64, 32);
        for (name, matrix, expected) in [
            ("identity", IDENTITY, painted_image(64, 32)),
            (
                "mirrored",
                mirrored,
                image(64, 32, CLEAR.1, |x, y| top_left(63 - x, y, 64, 32)),
            ),
            ("shifted", shifted, image(64, 32, CLEAR.1, right)),
        ] {
            assert_image(&draw(matrix), &expected, name);
        }
    }

    /// 64 バイトの定数を 2 つの slot に分けて渡すと、引数の順によらず slot の昇順に連結され、1 つで渡した画像と同じになる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn constants_split_over_two_slots_draw_the_same_image() {
        let d = open();
        let depth = Some(DepthFormat::Depth32Float);
        let whole = admitted_render(&d, false, depth);
        let split = admitted_render_with_slots(&d, false, &[3, 0, 1], depth);
        let buffer = vertices(&d, &TOP_LEFT);
        let config = depth_config(1.0, CompareFunction::Less);
        // 左右の反転は前半の 32 バイト、右へのずらしは後半の 32 バイトにある。
        let mut matrix = IDENTITY;
        matrix[0] = -1.0;
        matrix[12] = 1.0;
        let bytes: Vec<u8> = matrix.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let (low, high) = bytes.split_at(32);

        let one = draw_with_depth(&d, &whole, config, &buffer, matrix);
        let expected = image(64, 32, CLEAR.1, |x, y| {
            x >= 32 && top_left(95 - x, y, 64, 32)
        });
        assert_image(&one, &expected, "one slot");
        let constants = [ConstantBinding::new(3, high), ConstantBinding::new(1, low)];
        let two = draw_constants_with_depth(&d, &split, config, &buffer, &constants);
        assert_eq!(two, one);
    }
}
