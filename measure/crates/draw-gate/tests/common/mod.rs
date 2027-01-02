//! 作り物のログ。記録の行の書式に、試験の側で 1 回だけ計算した正解の SHA-256 を差し込む。

use std::sync::OnceLock;

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::draw_gate_inputs::{
    DRAW_GATE_FRAME_COUNT, DRAW_GATE_HEIGHT, DRAW_GATE_WIDTH, DrawGateRow, reference_image,
};
use measure_draw_gate::records::RecordKey;

pub const PIXELS: u64 = DRAW_GATE_WIDTH as u64 * DRAW_GATE_HEIGHT as u64;

/// 行の値の欄。
#[derive(Clone)]
pub struct Fields {
    pub sha: String,
    pub matched: u64,
    pub stray: u64,
    pub near: u64,
    pub max_diff: u8,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 正解と違う、どの行でも同じ SHA-256。
pub fn wrong_sha() -> String {
    hex(&sha256_bytes(b"not the reference"))
}

fn reference_sha(row: DrawGateRow, frame: u32) -> &'static str {
    static SHAS: OnceLock<Vec<(DrawGateRow, u32, String)>> = OnceLock::new();
    let shas = SHAS.get_or_init(|| {
        DrawGateRow::ALL
            .into_iter()
            .flat_map(|row| (0..DRAW_GATE_FRAME_COUNT).map(move |frame| (row, frame)))
            .map(|(row, frame)| {
                let image = reference_image(row, frame).unwrap();
                (row, frame, hex(&sha256_bytes(&image)))
            })
            .collect()
    });
    let found = shas.iter().find(|(r, f, _)| *r == row && *f == frame);
    &found.unwrap().2
}

/// 正解どおりの値。
pub fn good(key: &RecordKey) -> Fields {
    Fields {
        sha: reference_sha(key.row, key.frame).to_owned(),
        matched: u64::from(key.row.draws()),
        stray: 0,
        near: PIXELS,
        max_diff: 0,
    }
}

pub fn line(key: &RecordKey, fields: &Fields) -> String {
    let Fields {
        sha,
        matched,
        stray,
        near,
        max_diff,
    } = fields;
    // `RecordKey` の表示は、記録の行の先頭の 4 欄と同じ綴り。
    format!(
        "draw-gate: {key} sha256={sha} drawn_matched={matched} stray={stray} near={near} \
        max_diff={max_diff}"
    )
}

/// 全部の組の行。`edit` が行ごとの値を変える。
pub fn lines(edit: impl Fn(&RecordKey, &mut Fields)) -> Vec<String> {
    RecordKey::all()
        .map(|key| {
            let mut fields = good(&key);
            edit(&key, &mut fields);
            line(&key, &fields)
        })
        .collect()
}

pub fn log(edit: impl Fn(&RecordKey, &mut Fields)) -> Vec<u8> {
    let mut text = lines(edit).join("\n");
    text.push('\n');
    text.into_bytes()
}
