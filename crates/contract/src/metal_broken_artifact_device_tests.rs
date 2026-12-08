//! 壊した binary archive・metallib を Metal の読み込みに渡して結果を区別する試験の枠と、
//! device に触らない部品（TASK-500 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。部品は、壊し方・読み込ませる種類・設定・観察の値・
//! 子の出力の行と親の観察の行の書式・`Reading` を決める関数で、どこでも流れる。
//! 解析に失敗する入力は `None` で返し、panic しない。

use std::ffi::OsStr;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::PipelineHandle;

/// 成果物のバイト列の壊し方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Breakage {
    FlipSparse,
    FlipHead,
    TruncateHalf,
    ZeroFill,
    Empty,
}

impl Breakage {
    /// 固定の順の全件。
    const ALL: [Breakage; 5] = [
        Breakage::FlipSparse,
        Breakage::FlipHead,
        Breakage::TruncateHalf,
        Breakage::ZeroFill,
        Breakage::Empty,
    ];

    fn name(self) -> &'static str {
        match self {
            Breakage::FlipSparse => "flip-sparse",
            Breakage::FlipHead => "flip-head",
            Breakage::TruncateHalf => "truncate-half",
            Breakage::ZeroFill => "zero-fill",
            Breakage::Empty => "empty",
        }
    }
}

/// `bytes` を壊した列。入力が空、または元と同じ列にしかならないときは `None`。
fn break_with(b: Breakage, bytes: &[u8]) -> Option<Vec<u8>> {
    let len = bytes.len();
    if len == 0 {
        return None;
    }
    let out = match b {
        Breakage::FlipSparse => {
            let mut positions = if len >= 4 {
                vec![len / 4, len / 2, len / 4 * 3 + (len % 4) * 3 / 4]
            } else {
                vec![0]
            };
            positions.dedup();
            let mut out = bytes.to_vec();
            for p in positions {
                out[p] ^= 0xff;
            }
            out
        }
        Breakage::FlipHead => {
            let mut out = bytes.to_vec();
            for byte in out.iter_mut().take(16) {
                *byte ^= 0xff;
            }
            out
        }
        Breakage::TruncateHalf => bytes[..len / 2].to_vec(),
        Breakage::ZeroFill => vec![0; len],
        Breakage::Empty => Vec::new(),
    };
    (out != bytes).then_some(out)
}

/// 読み込ませる成果物の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Variant {
    Valid,
    OtherFunction,
    Break(Breakage),
}

impl Variant {
    /// 固定の順の全件。
    const ALL: [Variant; 7] = [
        Variant::Valid,
        Variant::OtherFunction,
        Variant::Break(Breakage::FlipSparse),
        Variant::Break(Breakage::FlipHead),
        Variant::Break(Breakage::TruncateHalf),
        Variant::Break(Breakage::ZeroFill),
        Variant::Break(Breakage::Empty),
    ];

    fn name(self) -> &'static str {
        match self {
            Variant::Valid => "valid",
            Variant::OtherFunction => "other-function",
            Variant::Break(b) => b.name(),
        }
    }

    fn from_name(name: &str) -> Option<Variant> {
        Variant::ALL.into_iter().find(|v| v.name() == name)
    }
}

/// 子に渡す検査の設定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Setting {
    Normal,
    Validation,
}

impl Setting {
    fn name(self) -> &'static str {
        match self {
            Setting::Normal => "normal",
            Setting::Validation => "validation",
        }
    }

    /// 子の環境に渡す `MTL_SHADER_VALIDATION` の値。`None` は変数を外す。
    fn env_value(self) -> Option<&'static str> {
        match self {
            Setting::Normal => None,
            Setting::Validation => Some("1"),
        }
    }

    /// 子が自分の環境の変数から判定する設定。変数があれば検査つき。
    fn from_env(var: Option<&OsStr>) -> Setting {
        if var.is_some() {
            Setting::Validation
        } else {
            Setting::Normal
        }
    }

    /// 子の行の `validation=` の値。
    fn flag(self) -> &'static str {
        match self {
            Setting::Normal => "off",
            Setting::Validation => "on",
        }
    }

    fn from_flag(flag: &str) -> Option<Setting> {
        [Setting::Normal, Setting::Validation]
            .into_iter()
            .find(|s| s.flag() == flag)
    }
}

/// 成果物の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArtifactKind {
    Archive,
    Metallib,
}

impl ArtifactKind {
    fn name(self) -> &'static str {
        match self {
            ArtifactKind::Archive => "archive",
            ArtifactKind::Metallib => "metallib",
        }
    }

    fn from_name(name: &str) -> Option<ArtifactKind> {
        [ArtifactKind::Archive, ArtifactKind::Metallib]
            .into_iter()
            .find(|k| k.name() == name)
    }
}

/// 読み込みの観察の値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Observation {
    Loaded,
    RejectedAtArchive,
    RejectedAtPipeline,
    RejectedOther,
}

impl Observation {
    fn from_result(result: &Result<PipelineHandle, ContractError>) -> Observation {
        match result {
            Ok(_) => Observation::Loaded,
            Err(ContractError::ArtifactRejected { kind, .. }) => match *kind {
                "binary-archive" => Observation::RejectedAtArchive,
                "compute-pipeline" => Observation::RejectedAtPipeline,
                _ => Observation::RejectedOther,
            },
            Err(_) => Observation::RejectedOther,
        }
    }

    /// 種類ごとの名前。metallib は拒否を区別せず `rejected` とする。
    fn name(self, kind: ArtifactKind) -> &'static str {
        match (kind, self) {
            (_, Observation::Loaded) => "ok",
            (ArtifactKind::Archive, Observation::RejectedAtArchive) => "rejected-binary-archive",
            (ArtifactKind::Archive, Observation::RejectedAtPipeline) => "rejected-compute-pipeline",
            (ArtifactKind::Archive, Observation::RejectedOther) => "rejected-other",
            (ArtifactKind::Metallib, _) => "rejected",
        }
    }

    fn from_name(kind: ArtifactKind, name: &str) -> Option<Observation> {
        match (kind, name) {
            (_, "ok") => Some(Observation::Loaded),
            (ArtifactKind::Archive, "rejected-binary-archive") => {
                Some(Observation::RejectedAtArchive)
            }
            (ArtifactKind::Archive, "rejected-compute-pipeline") => {
                Some(Observation::RejectedAtPipeline)
            }
            (ArtifactKind::Archive, "rejected-other") | (ArtifactKind::Metallib, "rejected") => {
                Some(Observation::RejectedOther)
            }
            _ => None,
        }
    }
}

/// `fail_on_miss` の欄の字句。
fn fail_on_miss_name(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "true",
        Some(false) => "false",
        None => "none",
    }
}

/// 子が標準出力に出す 1 行の中身。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ChildLine {
    kind: ArtifactKind,
    validation: Setting,
    variant: Variant,
    fail_on_miss: Option<bool>,
    result: Observation,
}

impl ChildLine {
    fn render(&self) -> String {
        format!(
            "broken-child kind={} validation={} variant={} fail_on_miss={} result={}",
            self.kind.name(),
            self.validation.flag(),
            self.variant.name(),
            fail_on_miss_name(self.fail_on_miss),
            self.result.name(self.kind),
        )
    }

    /// 欄の順・名前・小文字・値の組が固定の形に合うときだけ読む。
    fn parse(line: &str) -> Option<ChildLine> {
        let mut it = line.split(' ');
        if it.next()? != "broken-child" {
            return None;
        }
        let kind = ArtifactKind::from_name(it.next()?.strip_prefix("kind=")?)?;
        let validation = Setting::from_flag(it.next()?.strip_prefix("validation=")?)?;
        let variant = Variant::from_name(it.next()?.strip_prefix("variant=")?)?;
        let fail_on_miss = match (kind, it.next()?.strip_prefix("fail_on_miss=")?) {
            (ArtifactKind::Archive, "true") => Some(true),
            (ArtifactKind::Archive, "false") => Some(false),
            (ArtifactKind::Metallib, "none") => None,
            _ => return None,
        };
        let result = Observation::from_name(kind, it.next()?.strip_prefix("result=")?)?;
        if it.next().is_some() {
            return None;
        }
        Some(ChildLine {
            kind,
            validation,
            variant,
            fail_on_miss,
            result,
        })
    }
}

/// 親の観察の行（binary archive）の中身。
#[derive(Debug, Clone, Copy)]
struct ArchiveRow {
    setting: Setting,
    variant: Variant,
    fail_on_miss: bool,
    result: Observation,
}

impl ArchiveRow {
    fn render(&self) -> String {
        format!(
            "broken-archive setting={} variant={} fail_on_miss={} result={}",
            self.setting.name(),
            self.variant.name(),
            self.fail_on_miss,
            self.result.name(ArtifactKind::Archive),
        )
    }
}

/// 親の観察の行（metallib）の中身。
#[derive(Debug, Clone, Copy)]
struct MetallibRow {
    setting: Setting,
    variant: Variant,
    result: Observation,
}

impl MetallibRow {
    fn render(&self) -> String {
        format!(
            "broken-metallib setting={} variant={} result={}",
            self.setting.name(),
            self.variant.name(),
            self.result.name(ArtifactKind::Metallib),
        )
    }
}

/// 壊した成果物の区別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    ValidControlFailed,
    MissControlNotDetected,
    RejectedAtLoad,
    Ignored,
    RejectedAtPipeline,
    Used,
    Mixed,
    SameAsValidControl,
    DiffersFromValidControl,
    Loaded,
    Rejected,
}

impl Reading {
    fn name(self) -> &'static str {
        match self {
            Reading::ValidControlFailed => "indeterminate:valid-control-failed",
            Reading::MissControlNotDetected => "indeterminate:miss-control-not-detected",
            Reading::RejectedAtLoad => "rejected-at-load",
            Reading::Ignored => "ignored",
            Reading::RejectedAtPipeline => "rejected-at-pipeline",
            Reading::Used => "used",
            Reading::Mixed => "indeterminate:mixed",
            Reading::SameAsValidControl => "same-as-valid-control",
            Reading::DiffersFromValidControl => "differs-from-valid-control",
            Reading::Loaded => "loaded",
            Reading::Rejected => "rejected",
        }
    }
}

/// `Reading` の行。`prefix` は `broken-archive`・`broken-metallib`。
fn reading_line(prefix: &str, setting: Setting, variant: Variant, reading: Reading) -> String {
    format!(
        "{prefix} reading setting={} variant={} reading={}",
        setting.name(),
        variant.name(),
        reading.name(),
    )
}

/// 全行が共有する設定。空、または設定が混ざる入力は呼び方の誤りなので panic にする。
fn single_setting(mut settings: impl Iterator<Item = Setting>) -> Setting {
    let first = settings.next().expect("rows must not be empty");
    assert!(settings.all(|s| s == first), "rows must share one setting");
    first
}

/// 1 つの設定の全行から、5 つの壊し方の `Reading` を固定の順で返す。欠けた行は一致しない側に流す。
fn read_archive_rows(rows: &[ArchiveRow]) -> Vec<(Variant, Reading)> {
    let setting = single_setting(rows.iter().map(|r| r.setting));
    let find = |variant: Variant, fail: bool| {
        rows.iter()
            .find(|r| r.variant == variant && r.fail_on_miss == fail)
            .map(|r| r.result)
    };
    let pair = |variant: Variant| (find(variant, true), find(variant, false));
    let baseline = match setting {
        Setting::Normal => {
            if find(Variant::Valid, true) != Some(Observation::Loaded) {
                Some(Reading::ValidControlFailed)
            } else if find(Variant::OtherFunction, true) != Some(Observation::RejectedAtPipeline) {
                Some(Reading::MissControlNotDetected)
            } else {
                None
            }
        }
        Setting::Validation => None,
    };
    Breakage::ALL
        .into_iter()
        .map(|b| {
            let variant = Variant::Break(b);
            let reading = match (setting, baseline) {
                (_, Some(r)) => r,
                (Setting::Validation, None) => match (pair(variant), pair(Variant::Valid)) {
                    ((Some(a), Some(b)), (Some(c), Some(d))) => {
                        if (a, b) == (c, d) {
                            Reading::SameAsValidControl
                        } else {
                            Reading::DiffersFromValidControl
                        }
                    }
                    _ => Reading::Mixed,
                },
                (Setting::Normal, None) => {
                    use Observation::{Loaded, RejectedAtArchive, RejectedAtPipeline};
                    match pair(variant) {
                        (Some(RejectedAtArchive), Some(RejectedAtArchive)) => {
                            Reading::RejectedAtLoad
                        }
                        (Some(RejectedAtPipeline), Some(Loaded)) => Reading::Ignored,
                        (Some(RejectedAtPipeline), Some(RejectedAtPipeline)) => {
                            Reading::RejectedAtPipeline
                        }
                        (Some(Loaded), Some(_)) => Reading::Used,
                        _ => Reading::Mixed,
                    }
                }
            };
            (variant, reading)
        })
        .collect()
}

/// metallib の全行から、5 つの壊し方の `Reading` を固定の順で返す。欠けた行は一致しない側に流す。
fn read_metallib_rows(rows: &[MetallibRow]) -> Vec<(Variant, Reading)> {
    let setting = single_setting(rows.iter().map(|r| r.setting));
    let find = |variant: Variant| rows.iter().find(|r| r.variant == variant).map(|r| r.result);
    let valid_failed =
        setting == Setting::Normal && find(Variant::Valid) != Some(Observation::Loaded);
    Breakage::ALL
        .into_iter()
        .map(|b| {
            let variant = Variant::Break(b);
            let reading = match (setting, valid_failed) {
                (_, true) => Reading::ValidControlFailed,
                (Setting::Validation, false) => match (find(variant), find(Variant::Valid)) {
                    // metallib の拒否は段で区別せず、読み込めたかどうかだけで比べる。
                    (Some(a), Some(b))
                        if matches!(a, Observation::Loaded) == matches!(b, Observation::Loaded) =>
                    {
                        Reading::SameAsValidControl
                    }
                    (Some(_), Some(_)) => Reading::DiffersFromValidControl,
                    _ => Reading::Mixed,
                },
                (Setting::Normal, false) => match find(variant) {
                    Some(Observation::Loaded) => Reading::Loaded,
                    Some(
                        Observation::RejectedOther
                        | Observation::RejectedAtArchive
                        | Observation::RejectedAtPipeline,
                    ) => Reading::Rejected,
                    None => Reading::Mixed,
                },
            };
            (variant, reading)
        })
        .collect()
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    use Observation::{Loaded, RejectedAtArchive, RejectedAtPipeline, RejectedOther};

    /// 長さが 4 の倍数でなくても、flip-sparse は 3 箇所を重ならずに壊す。
    #[test]
    fn flip_sparse_flips_three_distinct_positions_for_any_length() {
        for len in 4..=64usize {
            let src = vec![0u8; len];
            let out = break_with(Breakage::FlipSparse, &src).expect("changed");
            let flipped = out.iter().filter(|&&b| b == 0xff).count();
            assert_eq!(flipped, 3, "len={len}");
        }
    }

    fn arow(setting: Setting, variant: Variant, fail: bool, result: Observation) -> ArchiveRow {
        ArchiveRow {
            setting,
            variant,
            fail_on_miss: fail,
            result,
        }
    }

    /// 基準の 2 行と、壊し方ごとの (T, F) から 1 つの設定の全行を組む。
    fn archive_rows(
        setting: Setting,
        valid: (Observation, Observation),
        other: (Observation, Observation),
        breaks: [(Observation, Observation); 5],
    ) -> Vec<ArchiveRow> {
        let mut rows = vec![
            arow(setting, Variant::Valid, true, valid.0),
            arow(setting, Variant::Valid, false, valid.1),
            arow(setting, Variant::OtherFunction, true, other.0),
            arow(setting, Variant::OtherFunction, false, other.1),
        ];
        for (b, (t, f)) in Breakage::ALL.into_iter().zip(breaks) {
            rows.push(arow(setting, Variant::Break(b), true, t));
            rows.push(arow(setting, Variant::Break(b), false, f));
        }
        rows
    }

    fn readings(rows: &[ArchiveRow]) -> Vec<&'static str> {
        read_archive_rows(rows)
            .into_iter()
            .map(|(_, r)| r.name())
            .collect()
    }

    // ART-53
    #[test]
    fn breaking_changes_the_bytes_and_keeps_the_length_where_it_should() {
        let data: Vec<u8> = (1..=64).collect();
        for b in Breakage::ALL {
            let out = break_with(b, &data).expect("breakable input");
            assert_ne!(out, data, "{}", b.name());
            let expected_len = match b {
                Breakage::TruncateHalf => data.len() / 2,
                Breakage::Empty => 0,
                _ => data.len(),
            };
            assert_eq!(out.len(), expected_len, "{}", b.name());
        }
        let sparse = break_with(Breakage::FlipSparse, &data).unwrap();
        let changed: Vec<usize> = (0..data.len()).filter(|&i| sparse[i] != data[i]).collect();
        assert_eq!(changed, vec![16, 32, 48]);
        let head = break_with(Breakage::FlipHead, &data).unwrap();
        assert!((0..16).all(|i| head[i] == data[i] ^ 0xff));
        assert_eq!(head[16..], data[16..]);
        assert_eq!(
            break_with(Breakage::FlipHead, &[7, 8, 9]).unwrap(),
            vec![!7u8, !8, !9]
        );
        assert_eq!(break_with(Breakage::FlipSparse, &[5]).unwrap(), vec![!5u8]);
        assert_eq!(break_with(Breakage::ZeroFill, &data).unwrap(), vec![0; 64]);
        for b in Breakage::ALL {
            assert_eq!(break_with(b, &[]), None, "{}", b.name());
        }
        assert_eq!(break_with(Breakage::ZeroFill, &[0, 0, 0]), None);
        assert_eq!(break_with(Breakage::Empty, &[0]), Some(Vec::new()));
        assert_eq!(break_with(Breakage::TruncateHalf, &[0]), Some(Vec::new()));
    }

    #[test]
    fn observation_names_and_child_lines_round_trip() {
        let names: Vec<&str> = Variant::ALL.iter().map(|v| v.name()).collect();
        assert_eq!(
            names,
            [
                "valid",
                "other-function",
                "flip-sparse",
                "flip-head",
                "truncate-half",
                "zero-fill",
                "empty"
            ]
        );
        for v in Variant::ALL {
            assert_eq!(Variant::from_name(v.name()), Some(v));
        }
        assert_eq!(Variant::from_name("Valid"), None);
        assert_eq!(Setting::Normal.name(), "normal");
        assert_eq!(Setting::Validation.name(), "validation");
        assert_eq!(Setting::Normal.env_value(), None);
        assert_eq!(Setting::Validation.env_value(), Some("1"));
        assert_eq!(Setting::from_env(None), Setting::Normal);
        assert_eq!(
            Setting::from_env(Some(OsStr::new("1"))),
            Setting::Validation
        );
        assert_eq!(Setting::from_env(Some(OsStr::new(""))), Setting::Validation);

        let ok = Ok(PipelineHandle::__backend_new(1, 2));
        let rejected = |kind: &'static str| -> Result<PipelineHandle, ContractError> {
            Err(ContractError::ArtifactRejected {
                kind,
                reason: String::new(),
            })
        };
        assert_eq!(Observation::from_result(&ok), Loaded);
        assert_eq!(
            Observation::from_result(&rejected("binary-archive")),
            RejectedAtArchive
        );
        assert_eq!(
            Observation::from_result(&rejected("compute-pipeline")),
            RejectedAtPipeline
        );
        assert_eq!(Observation::from_result(&rejected("msl")), RejectedOther);
        assert_eq!(
            Observation::from_result(&Err(ContractError::Timeout)),
            RejectedOther
        );
        let all = [Loaded, RejectedAtArchive, RejectedAtPipeline, RejectedOther];
        let archive_names: Vec<&str> = all.iter().map(|o| o.name(ArtifactKind::Archive)).collect();
        assert_eq!(
            archive_names,
            [
                "ok",
                "rejected-binary-archive",
                "rejected-compute-pipeline",
                "rejected-other"
            ]
        );
        for o in all {
            assert_eq!(
                Observation::from_name(ArtifactKind::Archive, o.name(ArtifactKind::Archive)),
                Some(o)
            );
        }
        assert_eq!(RejectedAtPipeline.name(ArtifactKind::Metallib), "rejected");
        assert_eq!(
            Observation::from_name(ArtifactKind::Metallib, "rejected"),
            Some(RejectedOther)
        );
        assert_eq!(
            Observation::from_name(ArtifactKind::Metallib, "rejected-other"),
            None
        );
        assert_eq!(
            Observation::from_name(ArtifactKind::Archive, "rejected"),
            None
        );

        let line = ChildLine {
            kind: ArtifactKind::Archive,
            validation: Setting::Validation,
            variant: Variant::Break(Breakage::ZeroFill),
            fail_on_miss: Some(false),
            result: RejectedAtPipeline,
        };
        assert_eq!(
            line.render(),
            "broken-child kind=archive validation=on variant=zero-fill fail_on_miss=false result=rejected-compute-pipeline"
        );
        assert_eq!(ChildLine::parse(&line.render()), Some(line));
        let metallib = ChildLine {
            kind: ArtifactKind::Metallib,
            validation: Setting::Normal,
            variant: Variant::Valid,
            fail_on_miss: None,
            result: Loaded,
        };
        assert_eq!(
            metallib.render(),
            "broken-child kind=metallib validation=off variant=valid fail_on_miss=none result=ok"
        );
        assert_eq!(ChildLine::parse(&metallib.render()), Some(metallib));

        let good = metallib.render();
        let bad = [
            good.replace("broken-child", "broken-chile"),
            good.replace("kind=", "type="),
            good.replace(
                "kind=metallib validation=off",
                "validation=off kind=metallib",
            ),
            good.replace("validation=off", "validation=OFF"),
            good.replace("validation=off", "validation=maybe"),
            good.replace("variant=valid", "variant=Valid"),
            good.replace("fail_on_miss=none", "fail_on_miss=true"),
            good.replace("result=ok", "result=OK"),
            good.replace(" result=ok", ""),
            format!("{good} extra=1"),
            format!("{good} "),
            format!("{good}\n"),
            good.replace(' ', "  "),
            line.render()
                .replace("fail_on_miss=false", "fail_on_miss=none"),
            line.render()
                .replace("result=rejected-compute-pipeline", "result=rejected"),
            String::new(),
        ];
        for b in &bad {
            assert_eq!(ChildLine::parse(b), None, "{b}");
        }
    }

    #[test]
    fn archive_readings_follow_the_fixed_table() {
        use Setting::{Normal, Validation};
        let control = (Loaded, Loaded);
        let miss = (RejectedAtPipeline, Loaded);
        let rows = archive_rows(
            Normal,
            control,
            miss,
            [
                (RejectedAtArchive, RejectedAtArchive),
                (RejectedAtPipeline, Loaded),
                (RejectedAtPipeline, RejectedAtPipeline),
                (Loaded, RejectedAtPipeline),
                (RejectedAtArchive, RejectedAtPipeline),
            ],
        );
        assert_eq!(
            readings(&rows),
            [
                "rejected-at-load",
                "ignored",
                "rejected-at-pipeline",
                "used",
                "indeterminate:mixed"
            ]
        );
        let order: Vec<Variant> = read_archive_rows(&rows)
            .into_iter()
            .map(|(v, _)| v)
            .collect();
        assert_eq!(order, Variant::ALL[2..]);
        assert_eq!(
            rows[4].render(),
            "broken-archive setting=normal variant=flip-sparse fail_on_miss=true result=rejected-binary-archive"
        );
        assert_eq!(
            reading_line(
                "broken-archive",
                Normal,
                Variant::Break(Breakage::FlipHead),
                Reading::Ignored
            ),
            "broken-archive reading setting=normal variant=flip-head reading=ignored"
        );

        let mixed = [(RejectedOther, RejectedOther); 5];
        let failed = archive_rows(Normal, (RejectedAtArchive, Loaded), miss, mixed);
        assert_eq!(readings(&failed), ["indeterminate:valid-control-failed"; 5]);
        let undetected = archive_rows(Normal, control, (Loaded, Loaded), mixed);
        assert_eq!(
            readings(&undetected),
            ["indeterminate:miss-control-not-detected"; 5]
        );
        let both = archive_rows(Normal, (RejectedOther, Loaded), (Loaded, Loaded), mixed);
        assert_eq!(readings(&both), ["indeterminate:valid-control-failed"; 5]);
        assert_eq!(
            readings(&archive_rows(Normal, control, miss, mixed)),
            ["indeterminate:mixed"; 5]
        );

        // 欠けた行は一致しない側に流れる。
        assert_eq!(readings(&rows[..4]), ["indeterminate:mixed"; 5]);
        assert_eq!(
            readings(&rows[2..]),
            ["indeterminate:valid-control-failed"; 5]
        );

        // 検査つきの設定は Valid の組と同じかどうかだけ。基準が外れていても使わない。
        let same = (RejectedAtPipeline, RejectedAtPipeline);
        let checked = archive_rows(
            Validation,
            same,
            (Loaded, Loaded),
            [
                same,
                (RejectedAtPipeline, Loaded),
                (Loaded, RejectedAtPipeline),
                same,
                (Loaded, Loaded),
            ],
        );
        assert_eq!(
            readings(&checked),
            [
                "same-as-valid-control",
                "differs-from-valid-control",
                "differs-from-valid-control",
                "same-as-valid-control",
                "differs-from-valid-control"
            ]
        );
        assert_eq!(
            reading_line(
                "broken-archive",
                Validation,
                Variant::Break(Breakage::Empty),
                Reading::DiffersFromValidControl
            ),
            "broken-archive reading setting=validation variant=empty reading=differs-from-valid-control"
        );
    }

    #[test]
    fn metallib_readings_follow_the_fixed_table() {
        use Setting::{Normal, Validation};
        let mrow = |setting, variant, result| MetallibRow {
            setting,
            variant,
            result,
        };
        let rows = |setting, valid, breaks: [Observation; 5]| -> Vec<MetallibRow> {
            let mut rows = vec![mrow(setting, Variant::Valid, valid)];
            for (b, r) in Breakage::ALL.into_iter().zip(breaks) {
                rows.push(mrow(setting, Variant::Break(b), r));
            }
            rows
        };
        let names = |rows: &[MetallibRow]| -> Vec<&'static str> {
            read_metallib_rows(rows)
                .into_iter()
                .map(|(_, r)| r.name())
                .collect()
        };

        let normal = rows(
            Normal,
            Loaded,
            [Loaded, RejectedOther, Loaded, RejectedOther, RejectedOther],
        );
        assert_eq!(
            names(&normal),
            ["loaded", "rejected", "loaded", "rejected", "rejected"]
        );
        let order: Vec<Variant> = read_metallib_rows(&normal)
            .into_iter()
            .map(|(v, _)| v)
            .collect();
        assert_eq!(order, Variant::ALL[2..]);
        assert_eq!(
            normal[1].render(),
            "broken-metallib setting=normal variant=flip-sparse result=ok"
        );
        assert_eq!(
            normal[2].render(),
            "broken-metallib setting=normal variant=flip-head result=rejected"
        );
        assert_eq!(
            reading_line(
                "broken-metallib",
                Normal,
                Variant::Break(Breakage::Empty),
                Reading::Rejected
            ),
            "broken-metallib reading setting=normal variant=empty reading=rejected"
        );
        assert_eq!(
            reading_line(
                "broken-metallib",
                Normal,
                Variant::Break(Breakage::Empty),
                Reading::Loaded
            ),
            "broken-metallib reading setting=normal variant=empty reading=loaded"
        );

        let failed = rows(Normal, RejectedOther, [Loaded; 5]);
        assert_eq!(names(&failed), ["indeterminate:valid-control-failed"; 5]);
        assert_eq!(
            names(&normal[1..]),
            ["indeterminate:valid-control-failed"; 5]
        );
        assert_eq!(names(&normal[..1]), ["indeterminate:mixed"; 5]);

        let checked = rows(
            Validation,
            RejectedOther,
            [RejectedOther, Loaded, RejectedOther, Loaded, Loaded],
        );
        assert_eq!(
            names(&checked),
            [
                "same-as-valid-control",
                "differs-from-valid-control",
                "same-as-valid-control",
                "differs-from-valid-control",
                "differs-from-valid-control"
            ]
        );
    }

    #[test]
    fn missing_rows_never_read_as_same_or_used() {
        // 基準と対象の行がともに欠けても一致にならない。
        let none: Vec<ArchiveRow> = vec![arow(Setting::Validation, Variant::Valid, true, Loaded)];
        assert!(
            read_archive_rows(&none)
                .iter()
                .all(|(_, r)| *r == Reading::Mixed)
        );
        // fail_on_miss=false の行が欠けた Loaded は Used にならない。
        let mut rows = archive_rows(
            Setting::Normal,
            (Loaded, Loaded),
            (RejectedAtPipeline, RejectedAtPipeline),
            [(Loaded, Loaded); 5],
        );
        rows.retain(|r| !(r.variant == Variant::Break(Breakage::ALL[0]) && !r.fail_on_miss));
        let got = read_archive_rows(&rows);
        assert_eq!(got[0].1, Reading::Mixed);
        assert_eq!(got[1].1, Reading::Used);
        // metallib も同様。
        let mrows: Vec<MetallibRow> = vec![MetallibRow {
            setting: Setting::Validation,
            variant: Variant::Valid,
            result: Loaded,
        }];
        assert!(
            read_metallib_rows(&mrows)
                .iter()
                .all(|(_, r)| *r == Reading::Mixed)
        );
    }

    #[test]
    fn metallib_rejection_variants_read_as_rejected() {
        for rejected in [RejectedOther, RejectedAtArchive, RejectedAtPipeline] {
            let mut rows = vec![MetallibRow {
                setting: Setting::Normal,
                variant: Variant::Valid,
                result: Loaded,
            }];
            for b in Breakage::ALL {
                rows.push(MetallibRow {
                    setting: Setting::Normal,
                    variant: Variant::Break(b),
                    result: rejected,
                });
            }
            assert!(
                read_metallib_rows(&rows)
                    .iter()
                    .all(|(_, r)| *r == Reading::Rejected)
            );
        }
        // 検査つきでは、基準が RejectedOther で対象が別の拒否でも拒否同士は一致。
        let mut rows = vec![MetallibRow {
            setting: Setting::Validation,
            variant: Variant::Valid,
            result: RejectedOther,
        }];
        for b in Breakage::ALL {
            rows.push(MetallibRow {
                setting: Setting::Validation,
                variant: Variant::Break(b),
                result: RejectedAtPipeline,
            });
        }
        assert!(
            read_metallib_rows(&rows)
                .iter()
                .all(|(_, r)| *r == Reading::SameAsValidControl)
        );
    }
}
