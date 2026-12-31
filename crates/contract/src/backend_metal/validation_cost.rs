//! シェーダーの検証の有無で時間を比べる試験の、device に触らない部品（TASK-1571 のポインタ）。
//!
//! 流す順・カーネルと CPU の参照・流す人の指定の読み・結果の 1 行の書式を持つ。device の要る側は
//! `imp/pipeline_validation_cost.rs` で、子プロセスの枠は `validation_child`。
//! 結果の行は `measure/crates/validation-cost` が読む。書式の見本 `docs/validation-cost-line.example.json` を、
//! 書く側と読む側の試験の両方が照らす。

use std::ffi::OsString;
use std::fmt;
use std::time::Duration;

use fandhe_silicon_core::hash::sha256_bytes;

use super::validation_child::ChildVariables;

/// 投入の回数 `<cold>,<warmup>,<measured>` を渡す変数。無ければ測定の試験は流れない。
pub(super) const COUNTS_ENV: &str = "FS_TEST_VALIDATION_COST";
/// 流すソースの commit（40 桁の小文字の 16 進）を渡す変数。
pub(super) const COMMIT_ENV: &str = "FS_TEST_VALIDATION_COST_COMMIT";
/// Xcode の版を渡す変数。
pub(super) const XCODE_ENV: &str = "FS_TEST_VALIDATION_COST_XCODE";

/// 結果の行の印。
pub(super) const COST_MARK: &str = "validation-cost: ";
const SCHEMA: &str = "validation-cost/1";

/// 1 つの子の投入の合計の上限。
const MAX_SUBMISSIONS: usize = 4096;

/// 1 つの子がパイプラインを作る時間を測る回数。最初の 1 回は、コンパイラの用意を含む。
pub(super) const CREATIONS: usize = 21;

/// 1 つの threadgroup のスレッド数。
pub(super) const GROUP_THREADS: u32 = 64;

/// 投入の時間を測るカーネルの定数。作る時間を測るカーネルは `fresh_salt` を使う。
pub(super) const FIXED_SALT: u32 = 0x9e37_79b9;

/// `measured` が 1 以上で、合計が上限以下の投入の回数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Counts {
    pub(super) cold: usize,
    pub(super) warmup: usize,
    pub(super) measured: usize,
}

impl Counts {
    /// 各欄は ASCII の数字 1〜4 桁で、先頭の 0 は `0` だけを受ける。
    fn parse(text: &str) -> Option<Self> {
        let fields: Vec<usize> = text
            .split(',')
            .map(|field| {
                let digits = (1..=4).contains(&field.len())
                    && field.bytes().all(|b| b.is_ascii_digit())
                    && (field == "0" || !field.starts_with('0'));
                digits.then(|| field.parse().ok()).flatten()
            })
            .collect::<Option<_>>()?;
        let [cold, warmup, measured] = fields[..] else {
            return None;
        };
        let counts = Self {
            cold,
            warmup,
            measured,
        };
        (measured > 0 && counts.total() <= MAX_SUBMISSIONS).then_some(counts)
    }

    pub(super) fn total(self) -> usize {
        self.cold + self.warmup + self.measured
    }

    /// 親が子を待つ上限。作成と起動に 60 秒、投入 1 回に 200 ms を見込む。
    pub(super) fn child_limit(self) -> Duration {
        Duration::from_secs(60) + Duration::from_millis(200) * self.total() as u32
    }

    /// 子が自分で終わるまでの上限。生きている親は `child_limit` で先に止める。
    pub(super) fn self_limit(self) -> Duration {
        self.child_limit() + Duration::from_secs(60)
    }
}

/// このビルドで `debug_assert!` が働くか。release のビルドでは偽。
///
/// 条件つきのコンパイルにせず、`debug_assert!` の中の代入が走ったかを実行時に見る。
pub(super) fn is_debug_build() -> bool {
    let mut debug = false;
    debug_assert!({
        debug = true;
        debug
    });
    debug
}

/// 流す人の指定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Request {
    pub(super) counts: Counts,
    pub(super) repo_commit: String,
    pub(super) xcode_version: String,
}

impl Request {
    /// 環境変数から読む。`debug_build` のビルドは、指定が正しくても断る。
    ///
    /// エラーは流し方を示す文で、受けた値は入れない。
    pub(super) fn from_lookup(
        lookup: impl Fn(&str) -> Option<OsString>,
        debug_build: bool,
    ) -> Result<Self, String> {
        let text = |name| lookup(name)?.into_string().ok();
        let refused = |what: &str| {
            Err(format!(
                "this test measures time and was not started ({what}); run it alone with \
                {COUNTS_ENV}=<cold>,<warmup>,<measured> {COMMIT_ENV}=<40 hex digits> \
                {XCODE_ENV}=<version> cargo test --release -p fandhe-silicon-contract --features \
                backend-metal,native-blocking-wait,shader-validation --lib -- \
                --ignored --test-threads=1 --nocapture <test name>"
            ))
        };
        let Some(counts) = text(COUNTS_ENV).as_deref().and_then(Counts::parse) else {
            return refused("the submission counts are missing or invalid");
        };
        if debug_build {
            return refused("the build is not a release build");
        }
        let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
        let commit = text(COMMIT_ENV).filter(|c| c.len() == 40 && c.bytes().all(hex));
        let Some(repo_commit) = commit else {
            return refused("the commit is missing or invalid");
        };
        let version = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+');
        let xcode = text(XCODE_ENV).filter(|x| {
            x.len() <= 64
                && x.starts_with(|c: char| c.is_ascii_alphanumeric())
                && x.bytes().all(version)
        });
        let Some(xcode_version) = xcode else {
            return refused("the Xcode version is missing or invalid");
        };
        Ok(Self {
            counts,
            repo_commit,
            xcode_version,
        })
    }
}

/// 比べる腕。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Arm {
    /// 検証の変数の無いプロセスの、検証を指定しないパイプライン。
    Plain,
    /// 検証の変数を付けたプロセスの、検証を指定しないパイプライン。
    Loaded,
    /// 検証の変数を付けたプロセスの、検証を有効にしたパイプライン。
    Enabled,
}

impl Arm {
    const ALL: [Self; 3] = [Self::Plain, Self::Loaded, Self::Enabled];

    fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Loaded => "loaded",
            Self::Enabled => "enabled",
        }
    }

    pub(super) fn variables(self) -> ChildVariables {
        match self {
            Self::Plain => ChildVariables::Empty,
            Self::Loaded | Self::Enabled => ChildVariables::Validation,
        }
    }
}

/// 測るカーネル。どちらも `u32` の回り込む計算だけで、確保した範囲の中だけを触る。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kernel {
    /// 1 スレッドが 8 語を読み、1 語を書く。
    Memory,
    /// 1 スレッドが 1 語を読み、256 段の計算をして、1 語を書く。
    Arithmetic,
}

const READS: u32 = 8;
const READ_STRIDE: u32 = 4099;
const ROUNDS: u32 = 256;

impl Kernel {
    const ALL: [Self; 2] = [Self::Memory, Self::Arithmetic];

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Arithmetic => "arithmetic",
        }
    }

    /// カーネルの関数の名前。
    pub(super) fn entry(self) -> &'static str {
        match self {
            Self::Memory => "read_many",
            Self::Arithmetic => "compute_many",
        }
    }

    /// 入力と出力の語数で、スレッドの数。2 の累乗で、`GROUP_THREADS` の倍数。
    pub(super) fn elements(self) -> u32 {
        match self {
            Self::Memory => 1 << 20,
            Self::Arithmetic => 1 << 16,
        }
    }

    pub(super) fn input(self) -> Vec<u32> {
        (0..self.elements())
            .map(|i| i.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f))
            .collect()
    }

    /// 定数 `salt` を埋めた MSL。
    pub(super) fn source(self, salt: u32) -> String {
        let entry = self.entry();
        let mask = self.elements() - 1;
        let body = match self {
            Self::Memory => format!(
                "uint value = SALT;\n    \
                for (uint k = 0; k < {READS}; ++k) {{\n        \
                value += src[(gid + k * {READ_STRIDE}) & {mask}];\n    }}"
            ),
            Self::Arithmetic => format!(
                "uint value = src[gid];\n    \
                for (uint k = 0; k < {ROUNDS}; ++k) {{\n        \
                value ^= value << 13;\n        value ^= value >> 17;\n        \
                value ^= value << 5;\n        value += SALT;\n    }}"
            ),
        };
        format!(
            "#include <metal_stdlib>\nusing namespace metal;\nconstant uint SALT = {salt}u;\n\
            kernel void {entry}(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]], \
            uint gid [[thread_position_in_grid]]) {{\n    {body}\n    dst[gid] = value;\n}}\n"
        )
    }

    /// `source(salt)` と同じ計算の CPU の参照。
    pub(super) fn reference(self, salt: u32, src: &[u32]) -> Vec<u32> {
        let mask = self.elements() - 1;
        (0..self.elements())
            .map(|gid| match self {
                Self::Memory => (0..READS).fold(salt, |sum, k| {
                    let at = gid.wrapping_add(k * READ_STRIDE) & mask;
                    sum.wrapping_add(src[at as usize])
                }),
                Self::Arithmetic => (0..ROUNDS).fold(src[gid as usize], |mut value, _| {
                    value ^= value << 13;
                    value ^= value >> 17;
                    value ^= value << 5;
                    value.wrapping_add(salt)
                }),
            })
            .collect()
    }
}

/// 作る時間を測るカーネルの定数。前に作った物の写しを使わせないよう、`seed` と `index` ごとに変える。
///
/// 最上位のビットを立てて、`FIXED_SALT` と同じく 32 ビットの定数にする。
pub(super) fn fresh_salt(seed: u128, index: usize) -> u32 {
    let mut bytes = seed.to_le_bytes().to_vec();
    bytes.extend_from_slice(&(index as u64).to_le_bytes());
    let [a, b, c, d, ..] = sha256_bytes(&bytes);
    u32::from_le_bytes([a, b, c, d]) | 1 << 31
}

/// 1 つの子が測る組。`run` は腕ごとに 1 から数える。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Cell {
    pub(super) kernel: Kernel,
    pub(super) arm: Arm,
    pub(super) run: u32,
}

/// 腕の並びと逆の並びを続けて流す周回の数。腕ごとの run の数はこの 2 倍。
const LAPS: u32 = 3;

impl Cell {
    /// `kernel` の子を流す順。周回ごとに腕の並びを折り返し、時間とともに変わる影響を腕の間でそろえる。
    pub(super) fn plan(kernel: Kernel) -> Vec<Self> {
        let cell = |arm, run| Self { kernel, arm, run };
        (0..LAPS)
            .flat_map(|lap| {
                let forward = Arm::ALL.map(|arm| cell(arm, 2 * lap + 1));
                let back = Arm::ALL.map(|arm| cell(arm, 2 * lap + 2));
                forward.into_iter().chain(back.into_iter().rev())
            })
            .collect()
    }

    /// 子へ渡す綴り。
    pub(super) fn id(self) -> String {
        format!("{}/{}/{}", self.kernel.name(), self.arm.name(), self.run)
    }

    /// `id` の綴りだけを読む。
    pub(super) fn parse(id: &str) -> Option<Self> {
        Kernel::ALL
            .into_iter()
            .flat_map(Self::plan)
            .find(|cell| cell.id() == id)
    }
}

/// 1 回の投入の時間（ns）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Submission {
    /// 投入の直前から、完了の待ちの戻りまで。
    pub(super) submit_complete: u64,
    /// GPU の上の時間。取れなければ `None`。
    pub(super) gpu: Option<u64>,
}

/// GPU の開始と終了の時刻（秒）の差を ns にする。有限でない値と、終わりが始めより前の値は `None`。
pub(super) fn gpu_ns(start_seconds: f64, end_seconds: f64) -> Option<u64> {
    let ns = ((end_seconds - start_seconds) * 1e9).round();
    (ns.is_finite() && (0.0..1e18).contains(&ns)).then_some(ns as u64)
}

/// 完了した投入の並びに、GPU の時間が 1 つでもあるか。
///
/// 一部だけ取れないのは `null` で残す。1 つも無ければ測り方の誤りとみなし、結果の行を出さない。
pub(super) fn has_gpu_time(submissions: &[Submission]) -> bool {
    submissions.iter().any(|s| s.gpu.is_some())
}

/// 1 つの子の結果。`Display` は 1 行の JSON で、キーの順は固定。
///
/// 出力が CPU の参照と一致した子だけが作る。
#[derive(Debug, Clone)]
pub(super) struct CostLine {
    pub(super) cell: Cell,
    pub(super) request: Request,
    /// 親の試験が起動ごとに作り、18 の子の全部に渡す時刻（UTC の ns）。
    pub(super) launch_unix_ns: u64,
    pub(super) release: bool,
    pub(super) os_version: String,
    pub(super) device_name: String,
    /// パイプラインを作る時間（ns）。流した順。
    pub(super) creations: Vec<u64>,
    /// cold・warmup・計測の順。
    pub(super) submissions: Vec<Submission>,
    pub(super) kernel_sha256: [u8; 32],
    pub(super) input_sha256: [u8; 32],
    pub(super) output_sha256: [u8; 32],
    /// 流した試験の実行ファイル。
    pub(super) program_sha256: [u8; 32],
    pub(super) started_unix_s: u64,
    pub(super) ended_unix_s: u64,
}

/// 読む側（`measure_perf` の `DeviceName`）が受ける、device の名前の綴りか。測る前に確かめる。
///
/// 両側の試験が `docs/validation-cost-device-names.example.txt` を照らす。
pub(super) fn is_plain_name(name: &str) -> bool {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b" ._()+,-".contains(&b);
    (1..=128).contains(&name.len())
        && !name.starts_with([' ', '_'])
        && !name.ends_with(' ')
        && name.bytes().all(allowed)
}

impl fmt::Display for CostLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |values: Vec<String>| values.join(",");
        let hex = |digest: &[u8; 32]| -> String {
            digest.iter().map(|byte| format!("{byte:02x}")).collect()
        };
        let Cell { kernel, arm, run } = self.cell;
        let Counts {
            cold,
            warmup,
            measured,
        } = self.request.counts;
        let build = if self.release { "release" } else { "debug" };
        let submissions = self.submissions.iter().map(|s| {
            let gpu = s.gpu.map_or_else(|| "null".to_owned(), |ns| ns.to_string());
            format!("[{},{gpu}]", s.submit_complete)
        });
        write!(
            f,
            r#"{{"schema":"{SCHEMA}","kernel":"{}","arm":"{}","run":{run},"launch_unix_ns":{},"build":"{build}","#,
            kernel.name(),
            arm.name(),
            self.launch_unix_ns,
        )?;
        write!(
            f,
            r#""repo_commit":"{}","xcode_version":"{}","os_version":"{}","device_name":"{}","#,
            self.request.repo_commit, self.request.xcode_version, self.os_version, self.device_name,
        )?;
        write!(
            f,
            r#""elements":{},"counts":{{"cold":{cold},"warmup":{warmup},"measured":{measured}}},"#,
            kernel.elements(),
        )?;
        write!(
            f,
            r#""creation_ns":[{}],"submissions":[{}],"#,
            list(self.creations.iter().map(u64::to_string).collect()),
            list(submissions.collect()),
        )?;
        write!(
            f,
            r#""kernel_sha256":"{}","input_sha256":"{}","output_sha256":"{}","program_sha256":"{}","#,
            hex(&self.kernel_sha256),
            hex(&self.input_sha256),
            hex(&self.output_sha256),
            hex(&self.program_sha256),
        )?;
        write!(
            f,
            r#""started_unix_s":{},"ended_unix_s":{}}}"#,
            self.started_unix_s, self.ended_unix_s,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    fn request(
        counts: Option<&str>,
        commit: Option<&str>,
        xcode: Option<&str>,
        debug_build: bool,
    ) -> Result<Request, String> {
        let lookup = |name: &str| {
            let value = match name {
                COUNTS_ENV => counts,
                COMMIT_ENV => commit,
                XCODE_ENV => xcode,
                _ => panic!("unexpected variable"),
            };
            value.map(OsString::from)
        };
        Request::from_lookup(lookup, debug_build)
    }

    #[test]
    fn a_complete_request_is_accepted_in_a_release_build_only() {
        let read = |debug| request(Some("2,10,500"), Some(COMMIT), Some("26.0-17A1"), debug);
        let accepted = read(false).expect("accepted");
        assert_eq!(accepted.counts.total(), 512);
        assert_eq!(accepted.repo_commit, COMMIT);
        assert_eq!(accepted.xcode_version, "26.0-17A1");
        let reason = read(true).expect_err("debug build");
        assert!(reason.contains("not a release build"), "{reason}");
        assert!(reason.contains("cargo test --release"), "{reason}");
    }

    /// 桁あふれの検査も、cargo の既定では debug のビルドでだけ働く。それと比べるので、どちらのビルドでも意味がある。
    #[test]
    fn a_debug_build_is_told_from_a_release_build() {
        use std::hint::black_box;

        let overflow = std::panic::catch_unwind(|| black_box(u8::MAX) + black_box(1));
        assert_eq!(is_debug_build(), overflow.is_err());
    }

    #[test]
    fn a_missing_or_malformed_request_is_refused_without_its_value() {
        let too_many = "4000,90,90";
        for counts in [
            None,
            Some(""),
            Some("1,2"),
            Some("1,2,3,4"),
            Some("1,2,0"),
            Some("01,2,3"),
            Some("+1,2,3"),
            Some(" 1,2,3"),
            Some("1,2,10000"),
            Some(too_many),
        ] {
            let reason = request(counts, Some(COMMIT), Some("26"), false).expect_err("counts");
            assert!(reason.contains("submission counts"), "{counts:?}: {reason}");
            assert!(!reason.contains(too_many), "{reason}");
        }
        let upper = COMMIT.to_uppercase();
        for commit in [None, Some(""), Some("0123456"), Some(upper.as_str())] {
            let reason = request(Some("0,0,1"), commit, Some("26"), false).expect_err("commit");
            assert!(reason.contains("the commit is"), "{commit:?}: {reason}");
        }
        for xcode in [None, Some(""), Some("Xcode 26"), Some("-26"), Some("2\"6")] {
            let reason = request(Some("0,0,1"), Some(COMMIT), xcode, false).expect_err("xcode");
            assert!(reason.contains("the Xcode version is"), "{xcode:?}");
        }
    }

    #[test]
    fn the_limits_grow_with_the_counts() {
        let limit = |text| Counts::parse(text).expect("counts").child_limit();
        assert_eq!(limit("0,0,5"), Duration::from_secs(61));
        assert_eq!(limit("2,10,500"), Duration::from_millis(162_400));
        let counts = Counts::parse("2,10,500").expect("counts");
        assert!(counts.self_limit() > counts.child_limit());
    }

    #[test]
    fn the_plan_folds_the_arms_and_gives_each_six_runs() {
        for kernel in Kernel::ALL {
            let plan = Cell::plan(kernel);
            let ids: Vec<String> = plan.iter().take(6).map(|cell| cell.id()).collect();
            let name = kernel.name();
            assert_eq!(
                ids,
                [
                    "plain/1",
                    "loaded/1",
                    "enabled/1",
                    "enabled/2",
                    "loaded/2",
                    "plain/2"
                ]
                .map(|id| format!("{name}/{id}"))
            );
            for arm in Arm::ALL {
                let runs: Vec<u32> = plan
                    .iter()
                    .filter(|cell| cell.arm == arm)
                    .map(|cell| cell.run)
                    .collect();
                assert_eq!(runs, [1, 2, 3, 4, 5, 6]);
            }
            for cell in plan {
                assert_eq!(Cell::parse(&cell.id()), Some(cell));
            }
        }
        for id in [
            "",
            "memory/plain",
            "memory/plain/0",
            "memory/plain/7",
            "x/plain/1",
        ] {
            assert_eq!(Cell::parse(id), None, "{id}");
        }
    }

    #[test]
    fn only_the_plain_arm_runs_without_the_variables() {
        let variables = Arm::ALL.map(Arm::variables);
        assert_eq!(
            variables,
            [
                ChildVariables::Empty,
                ChildVariables::Validation,
                ChildVariables::Validation
            ]
        );
    }

    #[test]
    fn the_references_match_hand_computed_words() {
        for kernel in Kernel::ALL {
            assert!(kernel.elements().is_power_of_two());
            assert_eq!(kernel.elements() % GROUP_THREADS, 0);
            assert_eq!(kernel.input().len(), kernel.elements() as usize);
        }
        // 全部の語が 1 なら、和は定数 + 8。
        let ones = vec![1; Kernel::Memory.elements() as usize];
        let sums = Kernel::Memory.reference(u32::MAX, &ones);
        assert!(sums.iter().all(|&word| word == 7));
        // 1 語だけ立てると、届く添字は 0・4099・… の 8 つ手前。
        let mut one = vec![0; ones.len()];
        one[0] = 5;
        let sums = Kernel::Memory.reference(0, &one);
        assert_eq!(sums.iter().filter(|&&word| word == 5).count(), 8);
        assert_eq!((sums[0], sums[ones.len() - 4099]), (5, 5));
        // 0 は xorshift で動かないので、定数 0 では 0 のまま。
        let zeros = vec![0; Kernel::Arithmetic.elements() as usize];
        assert!(
            Kernel::Arithmetic
                .reference(0, &zeros)
                .iter()
                .all(|&word| word == 0)
        );
        let words = Kernel::Arithmetic.reference(FIXED_SALT, &Kernel::Arithmetic.input());
        assert_ne!(words[0], words[1]);
    }

    #[test]
    fn a_source_changes_only_in_its_constant() {
        for kernel in Kernel::ALL {
            let source = kernel.source(FIXED_SALT);
            let constant = format!("{FIXED_SALT}u");
            assert_eq!(source.matches(&constant).count(), 1, "{source}");
            assert_eq!(
                source.replace(&constant, "2147483649u"),
                kernel.source(2_147_483_649)
            );
            assert!(source.contains(&format!("kernel void {}(", kernel.entry())));
        }
        let salts: std::collections::HashSet<u32> =
            (0..CREATIONS).map(|index| fresh_salt(7, index)).collect();
        assert_eq!(salts.len(), CREATIONS);
        assert!(salts.iter().all(|salt| salt >> 31 == 1));
        assert!(!salts.contains(&fresh_salt(8, 0)));
    }

    #[test]
    fn a_gpu_time_is_never_filled_in() {
        assert_eq!(gpu_ns(2.0, 2.000_001_5), Some(1500));
        assert_eq!(gpu_ns(2.0, 2.0), Some(0));
        assert_eq!(gpu_ns(2.0, 1.0), None);
        assert_eq!(gpu_ns(f64::NAN, 1.0), None);
        assert_eq!(gpu_ns(0.0, f64::INFINITY), None);
    }

    #[test]
    fn a_child_without_any_gpu_time_is_refused() {
        let submissions = |gpu: &[Option<u64>]| -> Vec<Submission> {
            let submission = |gpu| Submission {
                submit_complete: 10,
                gpu,
            };
            gpu.iter().copied().map(submission).collect()
        };
        assert!(!has_gpu_time(&submissions(&[])));
        assert!(!has_gpu_time(&submissions(&[None, None, None])));
        // 一部だけ取れない子は、`null` のまま通す。0 も取れた時間。
        assert!(has_gpu_time(&submissions(&[None, Some(0), None])));
        assert!(has_gpu_time(&submissions(&[Some(1), Some(2)])));
    }

    #[test]
    fn a_device_name_follows_the_shared_examples() {
        let examples = include_str!("../../../../docs/validation-cost-device-names.example.txt");
        let mut accepted = 0;
        for line in examples.lines() {
            let (expected, name) = line.split_once(" [").expect("example");
            let name = name.strip_suffix(']').expect("example");
            assert_eq!(is_plain_name(name), expected == "accept", "{line}");
            accepted += usize::from(expected == "accept");
        }
        assert_eq!((accepted, examples.lines().count()), (4, 15));
        assert!(is_plain_name(&"x".repeat(128)));
        assert!(!is_plain_name(&"x".repeat(129)));
        assert!(!is_plain_name("a\nb"));
    }

    /// 書式の見本は、読む側（`measure/crates/validation-cost`）の試験も照らす。
    #[test]
    fn the_line_is_the_documented_example() {
        let line = CostLine {
            cell: Cell::parse("memory/enabled/1").expect("cell"),
            request: request(Some("1,1,3"), Some(COMMIT), Some("0.0-example"), false)
                .expect("request"),
            launch_unix_ns: 946_684_919_000_000_001,
            release: true,
            os_version: "0.0.0".into(),
            device_name: "Example GPU".into(),
            creations: [300]
                .into_iter()
                .chain((0..CREATIONS as u64 - 1).map(|i| 100 + 10 * i))
                .collect(),
            submissions: [1, 2, 3, 4, 5]
                .into_iter()
                .enumerate()
                .map(|(i, gpu)| Submission {
                    submit_complete: 10 + i as u64,
                    gpu: Some(gpu),
                })
                .collect(),
            kernel_sha256: [0x11; 32],
            input_sha256: [0x22; 32],
            output_sha256: [0x33; 32],
            program_sha256: [0x44; 32],
            started_unix_s: 946_684_920,
            ended_unix_s: 946_684_950,
        };
        let example = include_str!("../../../../docs/validation-cost-line.example.json");
        assert_eq!(format!("{line}\n"), example);
    }
}
