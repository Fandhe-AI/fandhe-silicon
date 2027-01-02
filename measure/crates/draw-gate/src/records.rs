//! ログから記録の行を拾い、全部の組が抜けと重なりなくそろうことを確かめる。

use std::fmt;

use fandhe_silicon_core::parity::draw_gate_inputs::{
    DRAW_GATE_FRAME_COUNT, DRAW_GATE_RECORD_PREFIX, DrawGateArm, DrawGateRecord, DrawGateRow,
    DrawGateValidation,
};

use crate::JudgeError;

/// そろいを見る検証の指定。
pub const VALIDATIONS: [DrawGateValidation; 2] =
    [DrawGateValidation::Enabled, DrawGateValidation::Disabled];

/// 記録の行 1 つを区別する組。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordKey {
    /// 腕。
    pub arm: DrawGateArm,
    /// 行。
    pub row: DrawGateRow,
    /// フレーム番号。
    pub frame: u32,
    /// 検証の指定。
    pub validation: DrawGateValidation,
}

impl RecordKey {
    /// そろうべき組の全部。腕・行・フレーム・検証の指定の順の入れ子。
    pub fn all() -> impl Iterator<Item = Self> {
        DrawGateArm::ALL.into_iter().flat_map(|arm| {
            DrawGateRow::ALL.into_iter().flat_map(move |row| {
                (0..DRAW_GATE_FRAME_COUNT).flat_map(move |frame| {
                    VALIDATIONS.into_iter().map(move |validation| Self {
                        arm,
                        row,
                        frame,
                        validation,
                    })
                })
            })
        })
    }

    fn of(record: &DrawGateRecord) -> Self {
        Self {
            arm: record.arm(),
            row: record.row(),
            frame: record.frame(),
            validation: record.validation(),
        }
    }
}

impl fmt::Display for RecordKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let validation = match self.validation {
            DrawGateValidation::Enabled => "v",
            DrawGateValidation::Disabled => "n",
        };
        write!(
            f,
            "arm={} row={} frame={} validation={validation}",
            self.arm.name(),
            self.row.name(),
            self.frame,
        )
    }
}

/// 集めている途中の記録。
#[derive(Debug)]
pub struct Collector {
    /// [`RecordKey::all`] の順の置き場。
    slots: Vec<(RecordKey, Option<DrawGateRecord>)>,
}

impl Default for Collector {
    fn default() -> Self {
        Self::new()
    }
}

impl Collector {
    /// 空の状態。
    pub fn new() -> Self {
        Self {
            slots: RecordKey::all().map(|key| (key, None)).collect(),
        }
    }

    /// ログ 1 つ分の記録の行を足す。行の途中の印から行末までを読み、印の無い行は無視する。
    ///
    /// エラー: 読めない行は [`JudgeError::BrokenLine`]、同じ組の 2 つ目は [`JudgeError::Duplicate`]。
    pub fn add_log(&mut self, log: &[u8]) -> Result<(), JudgeError> {
        let prefix = DRAW_GATE_RECORD_PREFIX.as_bytes();
        for line in log.split(|&byte| byte == b'\n') {
            let Some(at) = line.windows(prefix.len()).position(|part| part == prefix) else {
                continue;
            };
            let record: DrawGateRecord = std::str::from_utf8(&line[at..])
                .ok()
                .and_then(|text| text.parse().ok())
                .ok_or(JudgeError::BrokenLine)?;
            let key = RecordKey::of(&record);
            // 読めた行の組は、必ず置き場の中にある。
            let (_, slot) = self
                .slots
                .iter_mut()
                .find(|(slot_key, _)| *slot_key == key)
                .ok_or(JudgeError::BrokenLine)?;
            if slot.replace(record).is_some() {
                return Err(JudgeError::Duplicate);
            }
        }
        Ok(())
    }

    /// 全部そろっていれば返す。足りなければ [`JudgeError::Missing`]。
    pub fn finish(self) -> Result<CompleteRecords, JudgeError> {
        let mut missing = self.slots.iter().filter(|(_, slot)| slot.is_none());
        if let Some(&(first, _)) = missing.next() {
            return Err(JudgeError::Missing {
                count: 1 + missing.count(),
                first,
            });
        }
        Ok(CompleteRecords {
            records: self
                .slots
                .into_iter()
                .filter_map(|(_, slot)| slot)
                .collect(),
        })
    }
}

/// 抜けも重なりもない記録。[`Collector::finish`] だけが作る。
#[derive(Debug)]
pub struct CompleteRecords {
    records: Vec<DrawGateRecord>,
}

impl CompleteRecords {
    /// 腕と行が同じ記録（全部のフレームと検証の指定）。
    pub fn group(
        &self,
        arm: DrawGateArm,
        row: DrawGateRow,
    ) -> impl Iterator<Item = &DrawGateRecord> {
        self.records
            .iter()
            .filter(move |record| record.arm() == arm && record.row() == row)
    }
}
