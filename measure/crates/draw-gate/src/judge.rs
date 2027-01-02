//! 正解の画像の SHA-256 の計算と、腕 × 行ごとの合否。

use std::fmt;

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::cpu_reference::ReferenceError;
use fandhe_silicon_core::parity::draw_gate_inputs::{
    DRAW_GATE_FRAME_COUNT, DRAW_GATE_HEIGHT, DRAW_GATE_WIDTH, DrawGateArm, DrawGateRecord,
    DrawGateRow, reference_image,
};
use fandhe_silicon_core::parity::pixel::T3;

use crate::records::CompleteRecords;

/// 判定の出力の行の先頭の印。記録の行の印を含まない。
pub const VERDICT_PREFIX: &str = "draw-gate-judge: ";

/// 行とフレームごとの、正解の画像の SHA-256。
#[derive(Debug)]
pub struct ReferenceDigests {
    digests: Vec<(DrawGateRow, u32, [u8; 32])>,
}

impl ReferenceDigests {
    /// 全部の行とフレームの正解を作って計算する。重いので 1 回だけ呼ぶ。
    pub fn compute() -> Result<Self, ReferenceError> {
        let mut digests = Vec::new();
        for row in DrawGateRow::ALL {
            for frame in 0..DRAW_GATE_FRAME_COUNT {
                let digest = sha256_bytes(&reference_image(row, frame)?);
                digests.push((row, frame, digest));
            }
        }
        Ok(Self { digests })
    }

    fn matches(&self, record: &DrawGateRecord) -> bool {
        self.digests.iter().any(|&(row, frame, digest)| {
            row == record.row() && frame == record.frame() && digest == record.sha256()
        })
    }
}

/// 合否の点。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Point {
    /// 同じ腕・行・フレームの、検証ありとなしの SHA-256 が同じ。
    Validation,
    /// 同じ行・フレーム・検証の指定の腕 `B` と SHA-256 が同じ。
    ArmB,
    /// 記録の `near` と `max_diff` が [`T3`] を満たす。
    T3,
    /// 件数が満点で、SHA-256 が正解と同じ。
    Drawn,
}

impl Point {
    /// 全部の点。出力の並びもこの順。
    pub const ALL: [Self; 4] = [Self::Validation, Self::ArmB, Self::T3, Self::Drawn];

    /// 出力に書く名前。
    pub const fn name(self) -> &'static str {
        match self {
            Self::Validation => "validation",
            Self::ArmB => "arm-b",
            Self::T3 => "t3",
            Self::Drawn => "drawn",
        }
    }
}

/// 腕 × 行の 1 組の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// 腕。
    pub arm: DrawGateArm,
    /// 行。
    pub row: DrawGateRow,
    /// 1 つ以上のフレームで落ちた点。[`Point::ALL`] の順。空なら合格。
    pub failed: Vec<Point>,
}

/// 全部の組の結果。[`fmt::Display`] が出力の全体（組ごとの行とまとめの行）を書く。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// 腕・行の順の組。
    pub groups: Vec<Group>,
}

impl Verdict {
    /// 合格した組の数。
    pub fn passed(&self) -> usize {
        self.groups.iter().filter(|g| g.failed.is_empty()).count()
    }

    /// 全部の組が合格か。
    pub fn all_passed(&self) -> bool {
        self.passed() == self.groups.len()
    }

    /// 腕 `B`・`W1`・`W2`・`W3` のどれかに不合格の組があるか。
    pub fn must_stop(&self) -> bool {
        self.groups.iter().any(|group| {
            !group.failed.is_empty()
                && match group.arm {
                    DrawGateArm::B | DrawGateArm::W1 | DrawGateArm::W2 | DrawGateArm::W3 => true,
                    DrawGateArm::DPlain | DrawGateArm::DInd | DrawGateArm::DIcb => false,
                }
        })
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for group in &self.groups {
            let result = if group.failed.is_empty() {
                "pass"
            } else {
                "fail"
            };
            let names: Vec<&str> = group.failed.iter().map(|p| p.name()).collect();
            let failed = if names.is_empty() {
                "-".to_owned()
            } else {
                names.join(",")
            };
            writeln!(
                f,
                "{VERDICT_PREFIX}arm={} row={} result={result} failed={failed}",
                group.arm.name(),
                group.row.name(),
            )?;
        }
        writeln!(
            f,
            "{VERDICT_PREFIX}groups={} passed={} must_stop={}",
            self.groups.len(),
            self.passed(),
            self.must_stop(),
        )
    }
}

/// 腕 × 行ごとに、全部のフレームと検証の指定を通して 4 つの点を独立に求める。
pub fn judge(records: &CompleteRecords, reference: &ReferenceDigests) -> Verdict {
    let groups = DrawGateArm::ALL
        .into_iter()
        .flat_map(|arm| DrawGateRow::ALL.into_iter().map(move |row| (arm, row)))
        .map(|(arm, row)| Group {
            arm,
            row,
            failed: Point::ALL
                .into_iter()
                .filter(|&point| {
                    records
                        .group(arm, row)
                        .any(|record| !holds(point, record, records, reference))
                })
                .collect(),
        })
        .collect();
    Verdict { groups }
}

fn holds(
    point: Point,
    record: &DrawGateRecord,
    records: &CompleteRecords,
    reference: &ReferenceDigests,
) -> bool {
    let same_frame = |other: &&DrawGateRecord| other.frame() == record.frame();
    match point {
        Point::Validation => records
            .group(record.arm(), record.row())
            .filter(same_frame)
            .all(|other| other.sha256() == record.sha256()),
        Point::ArmB => records
            .group(DrawGateArm::B, record.row())
            .filter(same_frame)
            .filter(|other| other.validation() == record.validation())
            .all(|other| other.sha256() == record.sha256()),
        Point::T3 => satisfies_t3(record),
        Point::Drawn => {
            record.drawn_matched() as u64 == u64::from(record.row().draws())
                && record.stray_pixels() == 0
                && reference.matches(record)
        }
    }
}

/// `compare_pixels` と同じ式を、記録の件数に当てる。
fn satisfies_t3(record: &DrawGateRecord) -> bool {
    let pixels = u128::from(DRAW_GATE_WIDTH) * u128::from(DRAW_GATE_HEIGHT);
    record.near() as u128 * u128::from(T3.min_near_denominator())
        >= pixels * u128::from(T3.min_near_numerator())
        && record.max_channel_diff() <= T3.max_channel_diff()
}
