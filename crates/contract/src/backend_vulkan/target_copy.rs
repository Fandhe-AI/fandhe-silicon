//! Vulkan の描画先からバッファへの写しの、device に触らない部品（TASK-603 のポインタ。説明は `docs/vulkan-target-copy.md`）。
//!
//! 記録の時点の照らし、1 件の積み方、描画先に中身があるかの記録を持つ。表と錠は呼ぶ側が扱う。

use ash::vk;
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::graphics::{
    AttachmentAspect, AttachmentContentUse, AttachmentContents, AttachmentResource,
    AttachmentShape, AttachmentSubresource, PixelFormat, offscreen_target_bytes,
    pixel_format_bytes, validate_copy_target_to_buffer,
};
use fandhe_silicon_core::memory::UsageRole;
use fandhe_silicon_core::texture::{TextureDimension, TextureExtent};
use fandhe_silicon_core::texture_format::TextureFormat;

use super::graphics::color_format;
use super::render_encoder::{RecordedTarget, TargetFacts, unknown};
use super::{RecordedBuffer, TransferOperand, check_transfer_operand, check_transfer_usage};

/// 失敗の値に載せる操作の名前。
const OP: &str = "copy_target_to_buffer";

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

/// 色の描画先 1 つに中身があるかと、全体を最後に書いた投入。
///
/// 記録の時点では変えない。投入が通ったのと同じ錠の中で `written` を呼ぶので、記録した順ではなく投入した順で決まる。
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

    /// 描画先の全体を書く投入が通った後に呼ぶ。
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

    use fandhe_silicon_core::memory::BufferUsage;

    use super::super::TransferEntry;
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
