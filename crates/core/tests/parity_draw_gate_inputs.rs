//! 描画の比較の入力・正解の画像・比べ・記録の行の確認（TASK-855）。
//!
//! 期待は手で書いた値か、この試験の中の計算で作る。

use std::ffi::OsString;

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::draw_gate_inputs::{
    DRAW_GATE_CLEAR_BYTES, DRAW_GATE_CLEAR_COLOR, DRAW_GATE_FRAME_COUNT, DRAW_GATE_HEIGHT,
    DRAW_GATE_RECORD_PREFIX, DRAW_GATE_VALIDATION_ENVS, DRAW_GATE_WIDTH, DrawGateArm,
    DrawGateCompareError, DrawGateRecord, DrawGateRecordError, DrawGateRow, DrawGateValidation,
    DrawGateValidationError, compare_draw_frame, draw_gate_color, draw_gate_vertex_bytes,
    reference_image,
};

const IMAGE_BYTES: usize = 512 * 512 * 4;

fn row(name: &str) -> DrawGateRow {
    DrawGateRow::from_name(name).unwrap()
}

#[test]
fn rows_have_fixed_order_and_unique_names() {
    let names: Vec<String> = DrawGateRow::ALL.iter().map(|r| r.name()).collect();
    let mut expected = Vec::new();
    for n in ["n1000", "n10000", "n100000"] {
        for s in ["s0", "s10", "s1"] {
            for d in ["d0", "d10", "d100"] {
                expected.push(format!("{n}_{s}_{d}"));
            }
        }
    }
    assert_eq!(names, expected);
    for r in DrawGateRow::ALL {
        assert_eq!(DrawGateRow::from_name(&r.name()), Some(r));
    }
    for bad in ["", "n1000_s0", "n1000_s0_d0 ", "N1000_s0_d0", "n2000_s0_d0"] {
        assert_eq!(DrawGateRow::from_name(bad), None);
    }
}

#[test]
fn state_changes_follow_the_draw_index() {
    let combos = |name: &str, indexes: &[u32]| -> Vec<u8> {
        indexes.iter().map(|&i| row(name).combo(i)).collect()
    };
    let indexes = [0, 1, 2, 3, 4, 9, 10, 19, 20, 30, 40];
    assert_eq!(combos("n1000_s0_d0", &indexes), [0; 11]);
    assert_eq!(
        combos("n1000_s10_d0", &indexes),
        [0, 0, 0, 0, 0, 0, 1, 1, 2, 3, 0]
    );
    assert_eq!(
        combos("n1000_s1_d0", &indexes),
        [0, 1, 2, 3, 0, 1, 2, 3, 0, 2, 0]
    );
    let r = row("n1000_s1_d0");
    let parts: Vec<(u8, u8)> = (0..4)
        .map(|i| (r.pipeline_index(i), r.vertex_buffer_index(i)))
        .collect();
    assert_eq!(parts, [(0, 0), (1, 0), (0, 1), (1, 1)]);
}

#[test]
fn dynamic_updates_follow_the_draw_index() {
    let flags = |name: &str| -> Vec<bool> {
        [0, 1, 9, 10, 11]
            .iter()
            .map(|&i| row(name).is_dynamic(i))
            .collect()
    };
    assert_eq!(flags("n1000_s0_d0"), [false; 5]);
    assert_eq!(flags("n1000_s0_d10"), [true, false, false, true, false]);
    assert_eq!(flags("n1000_s0_d100"), [true; 5]);
    assert_eq!(row("n1000_s0_d0").dynamic_count(), 0);
    assert_eq!(row("n1000_s0_d10").dynamic_count(), 100);
    assert_eq!(row("n1000_s0_d100").dynamic_count(), 1000);
    assert_eq!(row("n1000_s0_d10").dynamic_value(10, 3), 3);
    assert_eq!(row("n1000_s0_d10").dynamic_value(11, 3), 0);
    assert_eq!(row("n1000_s0_d100").dynamic_value(11, 258), 2);
}

#[test]
fn color_bytes_encode_index_combo_and_dynamic_value() {
    assert_eq!(draw_gate_color(0, 0, 0), [0, 0, 0, 128]);
    assert_eq!(draw_gate_color(65_536, 0, 0), [0, 0, 1, 128]);
    // 99,999 = 0x0001_869F
    assert_eq!(draw_gate_color(99_999, 0, 0), [159, 134, 1, 128]);
    assert_eq!(draw_gate_color(0, 1, 0), [0, 0, 2, 128]);
    assert_eq!(draw_gate_color(99_999, 3, 0), [159, 134, 7, 128]);
    assert_eq!(draw_gate_color(0, 0, 31), [0, 0, 248, 128]);
    assert_eq!(draw_gate_color(0, 0, 32), [0, 0, 0, 132]);
    assert_eq!(draw_gate_color(0, 0, 255), [0, 0, 248, 156]);
    assert_eq!(row("n1000_s1_d100").color(5, 3), [5, 0, 26, 128]);
}

#[test]
fn no_color_equals_the_clear_color() {
    assert_eq!(DRAW_GATE_CLEAR_COLOR, [0.02, 0.02, 0.03, 1.0]);
    assert_eq!(DRAW_GATE_CLEAR_BYTES, [5, 5, 8, 255]);
    for high in [0, 1 << 16] {
        for combo in 0..4 {
            for dynamic_value in 0..=u8::MAX {
                // 消去の色の R・G を持つ番号でも、A が一致しない。
                let color = draw_gate_color(high | 0x0505, combo, dynamic_value);
                assert_ne!(color, DRAW_GATE_CLEAR_BYTES);
                assert!(color[3] <= 156);
            }
        }
    }
}

#[test]
fn vertex_bytes_hold_offsets_mark_and_padding() {
    for mark in [0_u32, 1] {
        let mut expected = Vec::new();
        for [x, y] in [[-0.4_f32, -0.4], [0.4, -0.4], [0.0, 0.4]] {
            expected.extend_from_slice(&x.to_ne_bytes());
            expected.extend_from_slice(&y.to_ne_bytes());
            expected.extend_from_slice(&mark.to_ne_bytes());
            expected.extend_from_slice(&[0; 4]);
        }
        assert_eq!(draw_gate_vertex_bytes(mark).to_vec(), expected);
    }
}

#[test]
fn data_positions_put_dynamic_draws_first() {
    let r = row("n1000_s0_d10");
    let positions: Vec<Option<u32>> = [0, 10, 20, 1, 9, 11, 999, 1000, u32::MAX]
        .iter()
        .map(|&i| r.data_position(i))
        .collect();
    assert_eq!(
        positions,
        [
            Some(0),
            Some(1),
            Some(2),
            Some(100),
            Some(108),
            Some(109),
            Some(999),
            None,
            None
        ]
    );
    for r in DrawGateRow::ALL {
        let mut seen = vec![false; r.draws() as usize];
        for i in 0..r.draws() {
            let d = r.data_position(i).unwrap() as usize;
            assert!(!std::mem::replace(&mut seen[d], true), "{}", r.name());
            if !r.name().ends_with("_d10") {
                assert_eq!(d, i as usize);
            }
        }
    }
}

fn words(bytes: &[u8]) -> Vec<[u32; 2]> {
    let (words, rest) = bytes.as_chunks::<4>();
    assert!(rest.is_empty() && words.len().is_multiple_of(2));
    words
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[a, b]| [u32::from_ne_bytes(a), u32::from_ne_bytes(b)])
        .collect()
}

#[test]
fn data_bytes_match_the_positions() {
    for name in ["n1000_s0_d0", "n1000_s10_d10", "n1000_s1_d100"] {
        let r = row(name);
        let initial = words(&r.initial_data_bytes().unwrap());
        assert_eq!(initial.len(), 1000);
        for i in 0..1000 {
            assert_eq!(initial[r.data_position(i).unwrap() as usize], [i, 0]);
        }
    }
    let r = row("n1000_s0_d0");
    assert!(r.frame_data_bytes(2).unwrap().is_empty());
    let r = row("n1000_s0_d10");
    let expected: Vec<[u32; 2]> = (0..100).map(|k| [k * 10, 2]).collect();
    assert_eq!(words(&r.frame_data_bytes(2).unwrap()), expected);
    let r = row("n1000_s0_d100");
    let expected: Vec<[u32; 2]> = (0..1000).map(|i| [i, 3]).collect();
    assert_eq!(words(&r.frame_data_bytes(3).unwrap()), expected);
}

#[test]
fn state_runs_are_maximal_and_contiguous() {
    for r in DrawGateRow::ALL {
        let runs = r.state_runs().unwrap();
        let mut next = 0;
        for (k, run) in runs.iter().enumerate() {
            assert_eq!(run.start, next);
            assert!(run.end > run.start);
            next = run.end;
            let combo = r.combo(run.start);
            assert!(run.clone().all(|i| r.combo(i) == combo));
            if k > 0 {
                assert_ne!(r.combo(run.start - 1), combo);
            }
        }
        assert_eq!(next, r.draws());
    }
    assert_eq!(row("n1000_s0_d0").state_runs().unwrap().len(), 1);
    assert_eq!(row("n1000_s10_d0").state_runs().unwrap().len(), 100);
    assert_eq!(row("n1000_s1_d0").state_runs().unwrap().len(), 1000);
}

#[test]
fn reference_image_paints_the_leading_pixels_only() {
    assert_eq!(DRAW_GATE_WIDTH, 512);
    assert_eq!(DRAW_GATE_HEIGHT, 512);
    assert_eq!(DRAW_GATE_FRAME_COUNT, 4);
    let r = row("n1000_s0_d100");
    let image = reference_image(r, 3).unwrap();
    assert_eq!(image.len(), IMAGE_BYTES);
    let pixels = image.as_chunks::<4>().0;
    assert_eq!(pixels[0], [0, 0, 24, 128]);
    assert_eq!(pixels[511], [255, 1, 24, 128]);
    assert_eq!(pixels[512], [0, 2, 24, 128]);
    assert_eq!(pixels[999], [231, 3, 24, 128]);
    assert!(pixels[1000..].iter().all(|p| *p == [5, 5, 8, 255]));
    assert_eq!(image, reference_image(r, 3).unwrap());

    let last = reference_image(row("n100000_s0_d0"), 0).unwrap();
    let pixels = last.as_chunks::<4>().0;
    assert_eq!(pixels[99_999], [159, 134, 1, 128]);
    assert_eq!(pixels[100_000], [5, 5, 8, 255]);
}

#[test]
fn comparison_accepts_only_the_exact_image() {
    for r in DrawGateRow::ALL {
        let image = reference_image(r, 1).unwrap();
        let result = compare_draw_frame(r, 1, &image).unwrap();
        assert!(result.is_match(), "{}", r.name());
        assert_eq!(result.drawn_matched(), r.draws() as usize);
        assert_eq!(result.stray_pixels(), 0);
    }

    let r = row("n1000_s0_d0");
    let image = reference_image(r, 0).unwrap();
    let mut off_by_one = image.clone();
    off_by_one[4 * 999 + 2] += 1;
    let result = compare_draw_frame(r, 0, &off_by_one).unwrap();
    assert!(result.t3().is_match());
    assert!(!result.is_match());
    assert_eq!(result.drawn_matched(), 999);
    assert_eq!(result.stray_pixels(), 0);

    let mut stray = image.clone();
    stray[4 * 1000] += 1;
    let result = compare_draw_frame(r, 0, &stray).unwrap();
    assert!(!result.is_match());
    assert_eq!(result.drawn_matched(), 1000);
    assert_eq!(result.stray_pixels(), 1);

    for bad in [&image[..IMAGE_BYTES - 1], &[][..], &image[..4 * 1000]] {
        assert!(matches!(
            compare_draw_frame(r, 0, bad),
            Err(DrawGateCompareError::Input(_))
        ));
    }
    assert_eq!(
        compare_draw_frame(r, DRAW_GATE_FRAME_COUNT, &image),
        Err(DrawGateCompareError::FrameOutOfRange)
    );
}

fn values(v: [Option<&str>; 4]) -> [Option<OsString>; 4] {
    v.map(|v| v.map(OsString::from))
}

#[test]
fn validation_needs_all_or_nothing() {
    use DrawGateValidation::{Disabled, Enabled};
    use DrawGateValidationError::{Mixed, UnknownValue};

    assert_eq!(
        DRAW_GATE_VALIDATION_ENVS,
        [
            "MTL_DEBUG_LAYER",
            "MTL_SHADER_VALIDATION",
            "MTL_SHADER_VALIDATION_REPORT_TO_STDERR",
            "MTL_SHADER_VALIDATION_ABORT_ON_FAULT",
        ]
    );
    let decide = |v| DrawGateValidation::from_values(&values(v));
    assert_eq!(decide([Some("1"); 4]), Ok(Enabled));
    assert_eq!(decide([None; 4]), Ok(Disabled));
    assert_eq!(decide([Some("0"); 4]), Ok(Disabled));
    assert_eq!(decide([None, Some("0"), None, Some("0")]), Ok(Disabled));
    for k in 0..4 {
        let mut missing = [Some("1"); 4];
        missing[k] = None;
        assert_eq!(decide(missing), Err(Mixed));
        missing[k] = Some("0");
        assert_eq!(decide(missing), Err(Mixed));
        let mut only = [None; 4];
        only[k] = Some("1");
        assert_eq!(decide(only), Err(Mixed));
        for bad in ["", "2", "true", "1 "] {
            let mut unknown = [Some("1"); 4];
            unknown[k] = Some(bad);
            assert_eq!(decide(unknown), Err(UnknownValue));
        }
    }
    let shown = UnknownValue.to_string();
    assert_eq!(shown, "a validation variable has an unknown value");
}

#[cfg(unix)]
#[test]
fn validation_rejects_non_utf8_values() {
    use std::os::unix::ffi::OsStringExt;

    let mut v = values([Some("1"); 4]);
    v[2] = Some(OsString::from_vec(vec![0xff]));
    assert_eq!(
        DrawGateValidation::from_values(&v),
        Err(DrawGateValidationError::UnknownValue)
    );
}

#[test]
fn records_round_trip_for_every_arm() {
    let r = row("n1000_s10_d10");
    let image = reference_image(r, 2).unwrap();
    let names: Vec<&str> = DrawGateArm::ALL.iter().map(|a| a.name()).collect();
    assert_eq!(names, ["B", "W1", "W2", "W3", "D-plain", "D-ind", "D-icb"]);
    for arm in DrawGateArm::ALL {
        assert_eq!(DrawGateArm::from_name(arm.name()), Some(arm));
        for validation in [DrawGateValidation::Enabled, DrawGateValidation::Disabled] {
            let (record, comparison) = DrawGateRecord::new(arm, r, 2, validation, &image).unwrap();
            assert!(comparison.is_match());
            let line = record.to_string();
            assert!(line.starts_with(DRAW_GATE_RECORD_PREFIX) && !line.contains('\n'));
            assert_eq!(line.parse::<DrawGateRecord>(), Ok(record));
        }
    }
}

/// 記録は、正解ではなく渡した画像の SHA-256 と、その画像の件数を持つ。
#[test]
fn records_hold_the_digest_and_the_counts_of_the_given_image() {
    let r = row("n1000_s10_d10");
    let reference = reference_image(r, 2).unwrap();
    let mut image = reference.clone();
    // 塗る画素の 5 番を 1 だけ、塗らない画素の 1000 番を 7 だけ変える。
    image[4 * 5 + 2] += 1;
    image[4 * 1000] += 7;
    let (record, comparison) =
        DrawGateRecord::new(DrawGateArm::B, r, 2, DrawGateValidation::Disabled, &image).unwrap();
    assert!(!comparison.is_match());
    assert_eq!(record.sha256(), sha256_bytes(&image));
    assert_ne!(record.sha256(), sha256_bytes(&reference));
    assert_eq!(record.drawn_matched(), 999);
    assert_eq!(record.stray_pixels(), 1);
    assert_eq!(record.near(), 512 * 512 - 1);
    assert_eq!(record.max_channel_diff(), 7);
}

fn digest() -> String {
    "0123456789abcdef".repeat(4)
}

fn line() -> String {
    let digest = digest();
    format!(
        "draw-gate: arm=D-ind row=n1000_s1_d100 frame=3 validation=v sha256={digest} \
        drawn_matched=999 stray=2 near=262143 max_diff=7"
    )
}

#[test]
fn record_parses_a_fixed_line() {
    let record: DrawGateRecord = line().parse().unwrap();
    assert_eq!(record.arm(), DrawGateArm::DInd);
    assert_eq!(record.row(), row("n1000_s1_d100"));
    assert_eq!(record.frame(), 3);
    assert_eq!(record.validation(), DrawGateValidation::Enabled);
    assert_eq!(record.sha256()[..4], [0x01, 0x23, 0x45, 0x67]);
    assert_eq!(record.drawn_matched(), 999);
    assert_eq!(record.stray_pixels(), 2);
    assert_eq!(record.near(), 262_143);
    assert_eq!(record.max_channel_diff(), 7);
    assert_eq!(record.to_string(), line());
}

#[test]
fn broken_records_are_rejected() {
    use DrawGateRecordError::{Format, Range};

    let digest = digest();
    let upper = digest.to_uppercase();
    let format_cases = [
        ("draw-gate: ", ""),
        ("draw-gate: ", " draw-gate: "),
        ("arm=D-ind ", ""),
        ("arm=D-ind", "arm=D-ind arm=D-ind"),
        ("arm=D-ind", "arm=W4"),
        ("row=n1000_s1_d100", "row=n1_s1_d100"),
        ("frame=3 validation=v", "validation=v frame=3"),
        ("frame=3", "frame=03"),
        ("frame=3", "frame=+3"),
        ("frame=3", "frame=-1"),
        ("frame=3", "frame=3 extra=1"),
        ("frame=3", "frame=3 "),
        ("validation=v", "validation=x"),
        (digest.as_str(), &digest[1..]),
        (digest.as_str(), upper.as_str()),
        ("max_diff=7", "max_diff=256"),
        ("max_diff=7", "max_diff=7 "),
        ("max_diff=7", "max_diff=7\n"),
        (" max_diff=7", ""),
    ];
    for (from, to) in format_cases {
        let broken = line().replace(from, to);
        assert_ne!(broken, line());
        assert_eq!(broken.parse::<DrawGateRecord>(), Err(Format), "{broken:?}");
    }
    for (from, to) in [
        ("frame=3", "frame=4"),
        ("drawn_matched=999", "drawn_matched=1001"),
        ("stray=2", "stray=261145"),
        ("near=262143", "near=262145"),
    ] {
        let broken = line().replace(from, to);
        assert_eq!(broken.parse::<DrawGateRecord>(), Err(Range), "{broken:?}");
    }
    assert_eq!(Format.to_string(), "the record line has the wrong format");
}
