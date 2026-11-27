//! GPU の時計の分解能を測り、run ごとの記録を書く部品（TASK-2950・Issue #8400 のポインタ）。
//!
//! bin `gpu-resolution`（`src/bin/gpu-resolution/main.rs`）が [`run_main`] を呼ぶ。この module は bin の中だけにあり、
//! 1 回の実行で終わる CLI のプロセスの中だけで使う（lib の公開面には出さない）。測定の本体は
//! `measure_metal_gemm_arm::run_single_element_add_gpu_times`（macOS だけ）で、ここは次の順に進める。
//! 出力先と記録のファイルの事前確認、ビルドの設定、カーネルのソースの読み込み、機種の確認、測定の直前の probe、測定、
//! 測定の直後の probe、分解能の算出、記録の書き出し、結果の 1 行（順の本体は [`run_steps`]）。
//! probe は `scripts/metal-session.sh probe` を引数で受けたパスで起動し（固定の `/bin/sh` の包みの下で、パスと引数は位置パラメータ `"$@"` で渡す。文字列に連結しない）、
//! 標準出力を `measure_perf::probe::env_snapshot_from_probe` に渡す。終了コードが 0 でない・出力が上限を超える・
//! 断面を作れないときは、記録を書かずに失敗にする。記録は測定と 2 回の probe がすべて成功した後に
//! `publish_new`（固定したディレクトリの中の一時のファイルへ書き切って `hard_link` で公開）で 1 回だけ書く（既存のファイルは上書きしない）。ファイルを作る前の失敗では記録は残らない。
//! 最終の名前が残る失敗は 3 つある。記録を書いた後に標準出力へ書けない（または flush できない）とき、または公開して身元を
//! 確かめた後にディレクトリを同期できない（`publish::PublishError::Sync`。中身は書き切って同期済みで、欠けるのは障害の後に
//! 名前が残る保証だけ）ときは、終了コード 1 で有効な記録が残る。`hard_link` で公開した後に最終の名前の身元が書いた記述子と
//! 食い違う（`publish::PublishError::Mismatch`）ときは、終了コード 1 で最終の名前が残るが、有効な記録として扱わない
//! （別の run の ID で測り直す）。
//! どちらも、同じ run の ID の再実行は `FileExists` で測らずに止まる。
//! 分解能は計測の区間の GPU 時間の、異なる値の間の 0 でない最小の差で、異なる値が 2 つ未満なら `NoDistinctPair` で失敗にする。
//! 記録の組み立て（[`build_record`]）・分解能の算出・引数の解析は device に触れない純粋な関数で、
//! 失敗の文言は固定の英語にし、環境の値・probe の中身・パスを含めない。

#[cfg(unix)]
use crate::outdir::{DirFault, SecuredDir, hold_out_dir};
use crate::process::{FailureStage, RunFailure, TERM_GRACE, run_bounded};
#[cfg(unix)]
use crate::publish::{PublishError, publish_new};

/// Unix 以外では出力先を固定できない（測定の経路も無い）。型だけを置いて、非対応の経路までビルドできるようにする。
#[cfg(not(unix))]
pub(crate) struct SecuredDir;
use fandhe_silicon_core::hash::sha256_bytes;
use measure_clock_resolution::{
    Config, ResolutionError, args_from_os, check_time_order, distinct_differences, report_error,
    runs,
};
use measure_metal_gemm_arm::ArmError;
use measure_metal_gemm_arm::single_add::{
    ADDEND_VALUE, INITIAL_VALUE, LaunchTime, SingleAddGpuTimes, check_final_value,
};
use measure_metal_gemm_arm::source::{ELEMENTWISE_ADD_ENTRY, ELEMENTWISE_SOURCE_SHA256};
use measure_perf::evidence::{HashTable, VersionTable};
use measure_perf::jsonread;
use measure_perf::probe::{ProbeError, env_snapshot_from_probe};
use measure_perf::record::{
    AdapterBackend, BackendEnv, Body, BuildProfile, DeviceName, EnvSnapshot, Envelope, Environment,
    Evidence, Label, Machine, MachineCombination, Name, OptionToken, OsName, OutputHash,
    PerfSamplesBody, RecordError, RefId, RunRecord, Sha256, UtcTime, ValidationLayers, VersionText,
};
use measure_perf::sample::{PhaseSamples, SampleCounts, SubmissionSample};
use std::ffi::OsString;
use std::fmt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
#[cfg(target_os = "macos")]
use std::time::{SystemTime, UNIX_EPOCH};

/// 記録の `task_ids` に載せるタスクの ID。
pub(crate) const TASK_ID: &str = "TASK-2950";

/// 結果の 1 行の `clock` に載せる、GPU の時計の名前。
pub(crate) const CLOCK_GPU: &str = "gpu-command-buffer";

/// 計測の前に置く投入の回数。
pub(crate) const GPU_WARMUP: usize = 20;

/// 計測の区間の投入の回数。
pub(crate) const GPU_MEASURED: usize = 1_000;

/// 検証レイヤーの環境変数の名前（Metal の debug layer）。共通の crate の `parity::gemm_gate::DEBUG_LAYER_ENV` と同じ値で、
/// 一致は試験 `the_validation_layer_names_match_the_common_crate` が照らす（その定数は試験専用の feature の裏にあるので、
/// 通常の経路からは参照しない）。
pub(crate) const DEBUG_LAYER_ENV: &str = "MTL_DEBUG_LAYER";
/// 検証レイヤーの環境変数の名前（シェーダーの検証）。共通の crate の `parity::gemm_gate::SHADER_VALIDATION_ENV` と同じ値。
pub(crate) const SHADER_VALIDATION_ENV: &str = "MTL_SHADER_VALIDATION";

/// probe の標準出力を読む上限（バイト）。超えたら失敗にする。
pub(crate) const PROBE_MAX_BYTES: usize = 64 * 1024;

/// 記録の `library_versions` に載せる、依存の固定版（`measure/crates/metal-gemm-arm/Cargo.toml` の `=x.y.z` と同じ）。
pub(crate) const LIBRARY_VERSIONS: [(&str, &str); 3] = [
    ("objc2", "0.6.5"),
    ("objc2-core-graphics", "0.3.2"),
    ("objc2-metal", "0.3.2"),
];

/// 記録の機材の名前に当たる、実機の機種名。測る前に実機の機種名と完全一致を求める（この定数が比較の 1 か所）。
const EXPECTED_MACHINE_NAME: &str = "Mac mini";

/// 実機の機種名を読むコマンド。
const PROFILER_PROGRAM: &str = "/usr/sbin/system_profiler";

/// [`PROFILER_PROGRAM`] の引数。機種名（`machine_name`）だけを読めればよいので詳細度は最小にする。
const PROFILER_ARGS: [&str; 4] = ["-json", "-detailLevel", "mini", "SPHardwareDataType"];

/// 機種名を読むコマンドの出力を読む上限（バイト）。
pub(crate) const PROFILER_MAX_BYTES: usize = 256 * 1024;

/// ビルド時に埋め込む `measure/Cargo.lock`。
const CARGO_LOCK: &[u8] = include_bytes!("../../../../../Cargo.lock");

/// bin の失敗。文言は固定の英語で、環境の値・probe の中身・パスを含まない。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub(crate) enum GpuError {
    /// 引数の誤り。
    Usage(&'static str),
    /// 列の領域を確保できない。
    Allocation,
    /// 壁時計を読めない。
    Clock,
    /// 壁時計の終わりが始まりより前。
    InvalidTime,
    /// 出力先のディレクトリが無い。
    MissingDirectory,
    /// 書く先の記録のファイルの有無を調べられない（権限など。パスは含めない）。
    Precheck,
    /// 書く先の記録のファイルが既にある。
    FileExists,
    /// probe を起動できない・終了コードが 0 でない・出力が上限を超える。落ちた段（と止める段の後始末で確かめられなかったこと）を持つ。
    Probe(RunFailure),
    /// 出力先のディレクトリが、自分と root 以外に名前を差し替えられうる場所にある（何も書かずに拒む）。
    #[cfg(unix)]
    OutputDir(DirFault),
    /// 前後の probe の時刻が測定の区間を挟まない（秒の精度で `前 <= 開始 <= 終了 <= 後` が成り立たない）。
    ProbeTime(ProbeTimeFault),
    /// probe の出力から環境の断面を作れない。
    Snapshot(ProbeError),
    /// 測定の失敗。
    Measure(ArmError),
    /// カーネルのソースを読めない、または固定の sha256 と合わない。
    Source,
    /// 分解能を作れない（全投入が同じ値を含む）。
    Resolution(ResolutionError),
    /// 値が記録の欄の形に合わない、または測定の結果が投入の回数と食い違う。
    Value,
    /// この bin のビルドが記録を作れる形でない（何も測らずに拒む。理由は固定の種類だけ）。
    Build(BuildFault),
    /// 記録を作れない・書けない。
    Record(RecordError),
    /// 標準出力に書けない。
    Output,
    /// 実機の機種名を読めない、または記録の機材の名前と一致しない。
    Machine,
    /// 機種名を読むコマンドの起動・待ちが失敗した（落ちた段と止める段の後始末で確かめられなかったことを持つ。
    /// 文言は [`GpuError::Machine`] と同じ）。
    MachineCommand(RunFailure),
    /// この OS では測れない。
    Unsupported,
}

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(m) => write!(f, "usage: {m}"),
            Self::Allocation => f.write_str("cannot allocate memory"),
            Self::Clock => f.write_str("cannot read the wall clock"),
            Self::InvalidTime => f.write_str("invalid time value"),
            Self::MissingDirectory => f.write_str("output directory does not exist"),
            Self::Precheck => f.write_str("cannot check the record file"),
            Self::FileExists => f.write_str("record file already exists"),
            Self::Probe(_) => f.write_str("probe did not succeed"),
            #[cfg(unix)]
            Self::OutputDir(fault) => write!(f, "output directory is not safe: {fault}"),
            Self::ProbeTime(fault) => {
                write!(f, "probe time does not bracket the measurement: {fault}")
            }
            Self::Snapshot(e) => write!(f, "environment snapshot rejected: {e}"),
            Self::Measure(e) => write!(f, "measurement failed: {e}"),
            Self::Source => f.write_str("kernel source is unreadable or differs from the pin"),
            Self::Resolution(e) => write!(f, "resolution unavailable: {e}"),
            Self::Value => f.write_str("value cannot be recorded"),
            Self::Build(fault) => write!(f, "build cannot be recorded: {fault}"),
            Self::Record(e) => write!(f, "record failed: {e}"),
            Self::Output => f.write_str("cannot write the output"),
            Self::Machine | Self::MachineCommand(_) => {
                f.write_str("machine name could not be confirmed")
            }
            Self::Unsupported => f.write_str("measurement is supported on macOS only"),
        }
    }
}

impl std::error::Error for GpuError {}

impl GpuError {
    /// bin の終了コード。引数の誤り（[`GpuError::Usage`]）は 2、ほかの失敗は 1。
    /// 子の起動・待ちが失敗したときの失敗（落ちた段と後始末で確かめられなかったこと。それ以外の失敗は `None`）。
    pub(crate) fn process_failure(&self) -> Option<RunFailure> {
        match self {
            Self::Probe(failure) | Self::MachineCommand(failure) => Some(*failure),
            _ => None,
        }
    }

    pub(crate) fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            _ => 1,
        }
    }
}

impl From<ResolutionError> for GpuError {
    fn from(e: ResolutionError) -> Self {
        match e {
            ResolutionError::Allocation => Self::Allocation,
            ResolutionError::Usage(m) => Self::Usage(m),
            other => Self::Resolution(other),
        }
    }
}

/// bin の設定。引数で受ける値だけを持つ（どれも欠けると記録の欄が取得不能になるので必須）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GpuConfig {
    /// run の ID・回への参照・commit。
    pub(crate) base: Config,
    /// 記録を書くディレクトリ（作らない）。
    pub(crate) out_dir: PathBuf,
    /// 起動する probe のスクリプトのパス。
    pub(crate) probe_script: PathBuf,
    /// カーネルのソースのパス（固定の sha256 と照らす）。
    pub(crate) kernel_source: PathBuf,
    /// CPU の名前。
    pub(crate) cpu: DeviceName,
    /// OS の版。
    pub(crate) os_version: VersionText,
    /// rustc の版。
    pub(crate) rustc_version: VersionText,
    /// Xcode の版。
    pub(crate) xcode_version: VersionText,
    /// Metal toolchain の版。
    pub(crate) metal_toolchain: VersionText,
}

/// 引数（プログラム名を除く）を解析する。未知の引数・重複・値の欠け・必須の欠け・形に合わない値は `Err`。
pub(crate) fn parse_gpu_args(args: &[String]) -> Result<GpuConfig, GpuError> {
    const KEYS: [&str; 11] = [
        "--run-id",
        "--session-ref",
        "--repo-commit",
        "--out-dir",
        "--probe-script",
        "--kernel-source",
        "--cpu",
        "--os-version",
        "--rustc-version",
        "--xcode-version",
        "--metal-toolchain",
    ];
    let [
        run_id,
        session_ref,
        repo_commit,
        out_dir,
        probe_script,
        kernel_source,
        cpu,
        os_version,
        rustc_version,
        xcode_version,
        metal_toolchain,
    ] = parse_keys(args, &KEYS).map_err(GpuError::Usage)?;
    // 値が `-` で始まるものは、直前のオプションの値が欠けて次のオプションを値として取った形なので拒む
    // （`-` 始まりのパスは `./` を付けて渡す）。共有の解析は変えず、この bin の側で検査する。
    for value in [
        run_id,
        session_ref,
        repo_commit,
        out_dir,
        probe_script,
        kernel_source,
        cpu,
        os_version,
        rustc_version,
        xcode_version,
        metal_toolchain,
    ] {
        if value.is_some_and(|v| v.starts_with('-')) {
            return Err(GpuError::Usage("value must not start with '-'"));
        }
    }
    let base = parse_base(run_id, session_ref, repo_commit)?;
    if base.repo_commit.is_none() {
        return Err(GpuError::Usage("--repo-commit is required"));
    }
    fn required<'a>(v: Option<&'a str>, m: &'static str) -> Result<&'a str, GpuError> {
        v.ok_or(GpuError::Usage(m))
    }
    // パスの引数は空文字を受けない（空のパスは現在のディレクトリや起動の失敗に化けるため）。
    fn path_arg(
        v: Option<&str>,
        missing: &'static str,
        empty: &'static str,
    ) -> Result<PathBuf, GpuError> {
        match required(v, missing)? {
            "" => Err(GpuError::Usage(empty)),
            p => Ok(PathBuf::from(p)),
        }
    }
    let bad = |_: RecordError| GpuError::Usage("invalid value");
    let version =
        |v: Option<&str>, m: &'static str| VersionText::parse(required(v, m)?).map_err(bad);
    Ok(GpuConfig {
        base,
        out_dir: path_arg(
            out_dir,
            "--out-dir is required",
            "--out-dir must not be empty",
        )?,
        probe_script: path_arg(
            probe_script,
            "--probe-script is required",
            "--probe-script must not be empty",
        )?,
        kernel_source: path_arg(
            kernel_source,
            "--kernel-source is required",
            "--kernel-source must not be empty",
        )?,
        cpu: DeviceName::parse(required(cpu, "--cpu is required")?).map_err(bad)?,
        os_version: version(os_version, "--os-version is required")?,
        rustc_version: version(rustc_version, "--rustc-version is required")?,
        xcode_version: version(xcode_version, "--xcode-version is required")?,
        metal_toolchain: version(metal_toolchain, "--metal-toolchain is required")?,
    })
}

/// この bin のビルドを記録に使えない理由。文言は固定の英語で、値・パスを含まない。
///
/// 直すのが再ビルドか引数かを見分けられるように、条件ごとに分ける。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildFault {
    /// ビルドの印が無い（印を付けるビルドの手順で作っていない）。
    Unpinned,
    /// ビルドの印の commit が `--repo-commit` と一致しない。
    CommitMismatch,
    /// rustc に追加のフラグが渡った。
    ExtraRustflags,
    /// コード生成に関わるプロファイルの上書きが環境変数に在った。
    ProfileOverride,
    /// プロファイルが標準の dev・release のどちらでもない。
    Profile,
}

impl fmt::Display for BuildFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unpinned => "the build has no pin mark",
            Self::CommitMismatch => "the pinned commit differs from --repo-commit",
            Self::ExtraRustflags => "extra rustc flags were set",
            Self::ProfileOverride => "profile overrides were set in the environment",
            Self::Profile => "the build profile is neither the standard dev nor release",
        })
    }
}

/// ビルドの設定から決まる欄。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuildInfo {
    /// OS の呼び名。
    pub(crate) os_name: OsName,
    /// ビルドのプロファイル。
    pub(crate) build_profile: BuildProfile,
    /// 有効な target feature。
    pub(crate) target_features: Vec<OptionToken>,
    /// 検証レイヤーの有無。
    pub(crate) validation_layers: ValidationLayers,
    /// 埋め込んだ `measure/Cargo.lock` の sha256。
    pub(crate) cargo_lock_sha256: Sha256,
}

/// 埋め込んだ `measure/Cargo.lock` の sha256。
pub(crate) fn cargo_lock_sha256() -> Result<Sha256, GpuError> {
    Sha256::parse(&hex(&sha256_bytes(CARGO_LOCK))).map_err(|_| GpuError::Value)
}

/// ビルドで観測した値から、記録の `build_profile` を決める。
///
/// 受けるのは次の 2 組だけで、ほかは [`BuildFault::Profile`]（別のビルドの形を記録の値に寄せない）。
/// - `dev`: `PROFILE=debug`・ディレクトリ名 `debug`・`OPT_LEVEL=0`・`debug_assertions` が真
/// - `release`: `PROFILE=release`・ディレクトリ名 `release`・`OPT_LEVEL=3`・`debug_assertions` が偽
///
/// `dir` は `build.rs` が `OUT_DIR` から抜いたプロファイルのディレクトリ名で、`debug`・`release` のときだけ入り、
/// 形が想定と違う・カスタムプロファイルのときは空（失敗になる）。
pub(crate) fn profile_from(
    profile: &str,
    dir: &str,
    opt_level: &str,
    debug_assertions: bool,
) -> Result<BuildProfile, GpuError> {
    match (profile, dir, opt_level, debug_assertions) {
        ("debug", "debug", "0", true) => Ok(BuildProfile::Dev),
        ("release", "release", "3", false) => Ok(BuildProfile::Release),
        _ => Err(GpuError::Build(BuildFault::Profile)),
    }
}

/// コード生成に関わるプロファイルの上書きが環境変数に 1 つでも在れば [`BuildFault::ProfileOverride`]。
///
/// `overrides` は `build.rs` が埋めた、在った変数の名前のコンマ区切り（無ければ空）。
/// 見ているのは環境変数の上書きだけで、Cargo の設定ファイルの上書きは見ない。
pub(crate) fn reject_profile_overrides(overrides: &str) -> Result<(), GpuError> {
    if overrides.is_empty() {
        Ok(())
    } else {
        Err(GpuError::Build(BuildFault::ProfileOverride))
    }
}

/// ビルドの印が無ければ [`BuildFault::Unpinned`]、ビルド元の commit が `--repo-commit` と一致しなければ
/// [`BuildFault::CommitMismatch`]。
///
/// `pinned` は `build.rs` が環境変数 `CLOCK_RESOLUTION_PINNED_BUILD` から埋めた値で、40 桁の小文字の 16 進
/// （ビルド元の commit の SHA）のときだけ非空になる。空なら拒み、非空でも `repo_commit` と食い違えば拒む。
/// Cargo の設定（設定ファイルの package 単位の上書きなど）は bin から確かめられない。印が、設定を確かめたビルドで付いたかどうかも
/// bin には見分けられない（形と `--repo-commit` との一致だけを見る）。印の無いビルドは記録を作らない。
pub(crate) fn reject_unpinned_build(pinned: &str, repo_commit: &str) -> Result<(), GpuError> {
    let is_commit_id = pinned.len() == 40
        && pinned
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !is_commit_id {
        Err(GpuError::Build(BuildFault::Unpinned))
    } else if pinned != repo_commit {
        Err(GpuError::Build(BuildFault::CommitMismatch))
    } else {
        Ok(())
    }
}

/// rustc に追加のフラグが渡ったビルドなら [`BuildFault::ExtraRustflags`]。
///
/// `flags_set` は `build.rs` が埋めた印（フラグが空でなければ `"1"`、空なら空文字）。`RUSTFLAGS` や設定ファイルの
/// `rustflags` は、コード生成を変えて記録の `build_profile`・`target_features` を実際と食い違わせうるので通さない。
pub(crate) fn reject_extra_rustflags(flags_set: &str) -> Result<(), GpuError> {
    if flags_set.is_empty() {
        Ok(())
    } else {
        Err(GpuError::Build(BuildFault::ExtraRustflags))
    }
}

/// この bin のビルドが埋めた値から、記録の `build_profile` を決める（[`profile_from`]）。
///
/// コード生成に関わる上書きが環境にあるビルドは [`reject_profile_overrides`] で失敗にする。
pub(crate) fn embedded_build_profile() -> Result<BuildProfile, GpuError> {
    reject_profile_overrides(env!("CLOCK_RESOLUTION_PROFILE_OVERRIDES"))?;
    profile_from(
        env!("CLOCK_RESOLUTION_PROFILE"),
        env!("CLOCK_RESOLUTION_PROFILE_DIR"),
        env!("CLOCK_RESOLUTION_OPT_LEVEL"),
        cfg!(debug_assertions),
    )
}

/// ビルドで有効な target feature（cargo が build script に渡す `CARGO_CFG_TARGET_FEATURE`。コンマ区切り）を、
/// 並べ替えて重複を除いた記録の列にする。
///
/// 空文字の全体は feature なし。空の要素や `OptionToken` の形に合わない名前が 1 つでもあれば [`GpuError::Value`]。
pub(crate) fn target_features_from(list: &str) -> Result<Vec<OptionToken>, GpuError> {
    if list.is_empty() {
        return Ok(Vec::new());
    }
    let mut names: Vec<&str> = reserve(list.split(',').count())?;
    names.extend(list.split(','));
    names.sort_unstable();
    names.dedup();
    let mut out: Vec<OptionToken> = reserve(names.len())?;
    for n in names {
        out.push(OptionToken::parse(n).map_err(|_| GpuError::Value)?);
    }
    Ok(out)
}

/// 検証レイヤーの環境変数が 1 つでも在れば（値が `0` や空でも）有効として扱う。
///
/// 環境の読みは `lookup` で受ける（実行では `std::env::var_os`）。核の `ValidationLayerSetting` は
/// 両方がちょうど `"1"` のときだけ有効と読むが、記録では取りこぼさないよう、在るだけで有効にする。
pub(crate) fn validation_layers_from(
    lookup: impl Fn(&str) -> Option<OsString>,
) -> ValidationLayers {
    if [DEBUG_LAYER_ENV, SHADER_VALIDATION_ENV]
        .into_iter()
        .any(|name| lookup(name).is_some())
    {
        ValidationLayers::Enabled
    } else {
        ValidationLayers::Disabled
    }
}

impl BuildInfo {
    /// この bin のビルドと環境変数から作る。コンパイル時の設定の実際の値を書くだけで、選ばない。
    ///
    /// ビルドの印の判定（[`reject_unpinned_build`]）はこの中にある。[`run_with`]・[`run_steps`] は
    /// 呼び手が渡した [`BuildInfo`] を信じる（印の判定をやり直さない）。
    pub(crate) fn current(repo_commit: &str) -> Result<Self, GpuError> {
        reject_unpinned_build(env!("CLOCK_RESOLUTION_PINNED_BUILD"), repo_commit)?;
        reject_extra_rustflags(env!("CLOCK_RESOLUTION_RUSTFLAGS_SET"))?;
        let os_name = if cfg!(target_os = "macos") {
            OsName::Macos
        } else if cfg!(target_os = "linux") {
            OsName::Linux
        } else if cfg!(target_os = "windows") {
            OsName::Windows
        } else {
            return Err(GpuError::Unsupported);
        };
        Ok(Self {
            os_name,
            build_profile: embedded_build_profile()?,
            target_features: target_features_from(env!("CLOCK_RESOLUTION_TARGET_FEATURES"))?,
            validation_layers: validation_layers_from(|name| std::env::var_os(name)),
            cargo_lock_sha256: cargo_lock_sha256()?,
        })
    }
}

/// バイト列の小文字 16 進。
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn name(s: &str) -> Result<Name, GpuError> {
    Name::parse(s).map_err(|_| GpuError::Value)
}

fn sha(bytes: &[u8]) -> Result<Sha256, GpuError> {
    Sha256::parse(&hex(&sha256_bytes(bytes))).map_err(|_| GpuError::Value)
}

/// 投入ごとの時刻を標本の列にする。領域を確保できなければ [`GpuError::Allocation`]。
fn to_samples(times: &[LaunchTime]) -> Result<Vec<SubmissionSample>, GpuError> {
    let mut out: Vec<SubmissionSample> = reserve(times.len())?;
    out.extend(times.iter().map(|t| SubmissionSample {
        cpu_ns: t.cpu_ns,
        gpu_ns: Some(t.gpu_ns),
    }));
    Ok(out)
}

/// 計測の区間の GPU 時間（ns）の列。領域を確保できなければ [`GpuError::Allocation`]。
fn measured_gpu_ns(times: &[LaunchTime]) -> Result<Vec<u64>, GpuError> {
    let mut out: Vec<u64> = reserve(times.len())?;
    out.extend(times.iter().map(|t| t.gpu_ns));
    Ok(out)
}

/// 長さ `len` の空の列を、確保の失敗を [`ResolutionError::Allocation`] にして作る。
fn reserve<T>(len: usize) -> Result<Vec<T>, ResolutionError> {
    let mut out = Vec::new();
    out.try_reserve_exact(len)
        .map_err(|_| ResolutionError::Allocation)?;
    Ok(out)
}

/// 分解能と差の分布。
///
/// `resolution_ns` は、開始・終了時刻（浮動小数点の秒）の差を整数 ns に丸めた実行時間のうち、異なる値の間の
/// 0 でない最小差。丸めの前の浮動小数点の誤差で、隣り合う整数値が出ると 1 ns になり得るので、GPU の時計の刻みそのものとは
/// 限らない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GpuResolution {
    readings: u64,
    resolution_ns: u64,
    differences: Vec<u64>,
}

#[cfg(test)]
impl GpuResolution {
    /// 読んだ回数。
    pub(crate) fn readings(&self) -> u64 {
        self.readings
    }

    /// 異なる値の間の 0 でない最小の差（ns）。丸めた実行時間の差であり、GPU の時計の刻みそのものとは限らない
    /// （[`GpuResolution`] の説明を参照）。
    pub(crate) fn resolution_ns(&self) -> u64 {
        self.resolution_ns
    }

    /// 異なる値を昇順に並べたときの隣どうしの差（ns）を、昇順に並べた列。
    pub(crate) fn differences(&self) -> &[u64] {
        &self.differences
    }
}

/// GPU の時計の値（整数の ns）から、異なる値の間の 0 でない最小の差と、その差の分布を作る。
///
/// 空なら [`ResolutionError::Empty`]、異なる値が 2 つ未満（全部同じ値を含む）なら
/// [`ResolutionError::NoDistinctPair`]、列の領域を確保できなければ [`ResolutionError::Allocation`]。
fn gpu_resolution(values: &[u64]) -> Result<GpuResolution, ResolutionError> {
    if values.is_empty() {
        return Err(ResolutionError::Empty);
    }
    let mut differences = distinct_differences(values)?;
    differences.sort_unstable();
    let resolution_ns = *differences.first().ok_or(ResolutionError::NoDistinctPair)?;
    let readings = u64::try_from(values.len()).map_err(|_| ResolutionError::Overflow)?;
    Ok(GpuResolution {
        readings,
        resolution_ns,
        differences,
    })
}

/// 測定の結果から分解能を作る。計測の区間の GPU 時間だけを使い、全投入が同じ値なら
/// [`GpuError::Resolution`]（`NoDistinctPair`）にする。
pub(crate) fn resolution_of(times: &SingleAddGpuTimes) -> Result<GpuResolution, GpuError> {
    Ok(gpu_resolution(&measured_gpu_ns(&times.measured)?)?)
}

/// JSON の文字列リテラル（引用符つき）を `out` に直に書く。中間の `String` を確保しない。
fn write_json_string(out: &mut impl Write, s: &str) -> io::Result<()> {
    measure_perf::json::escape_string_with(s, |piece| out.write_all(piece.as_bytes()))
}

/// 結果の 1 行の JSON（欄の順は固定・末尾の改行なし）を `out` に書く。
fn write_summary_json(
    out: &mut impl Write,
    config: &Config,
    started: &UtcTime,
    ended: &UtcTime,
    clock: &str,
    r: &GpuResolution,
) -> io::Result<()> {
    out.write_all(b"{\"task_id\":")?;
    write_json_string(out, TASK_ID)?;
    for (key, value) in [
        ("run_id", config.run_id.as_str()),
        ("session_ref", config.session_ref.as_str()),
        ("started_utc", started.as_str()),
        ("ended_utc", ended.as_str()),
    ] {
        write!(out, ",\"{key}\":")?;
        write_json_string(out, value)?;
    }
    out.write_all(b",\"repo_commit\":")?;
    match &config.repo_commit {
        Some(c) => write_json_string(out, c.as_str())?,
        None => out.write_all(b"null")?,
    }
    out.write_all(b",\"clock\":")?;
    write_json_string(out, clock)?;
    write!(
        out,
        ",\"readings\":{},\"resolution_ns\":{},\"differences\":[",
        r.readings, r.resolution_ns
    )?;
    for (i, (value, count)) in runs(&r.differences).enumerate() {
        if i > 0 {
            out.write_all(b",")?;
        }
        write!(out, "[{value},{count}]")?;
    }
    out.write_all(b"]}")
}

/// 引数の列を、`keys` の並びの値の配列にする。未知の引数・値の欠け・重複は `Err`（[`GpuError::Usage`] の文言）。
fn parse_keys<'a, const N: usize>(
    args: &'a [String],
    keys: &[&str; N],
) -> Result<[Option<&'a str>; N], &'static str> {
    let mut values = [None; N];
    let mut it = args.iter();
    while let Some(key) = it.next() {
        let slot = keys
            .iter()
            .position(|k| *k == key.as_str())
            .and_then(|i| values.get_mut(i))
            .ok_or("unknown argument")?;
        let value = it.next().ok_or("missing value")?;
        if slot.replace(value.as_str()).is_some() {
            return Err("duplicate argument");
        }
    }
    Ok(values)
}

/// `--run-id`・`--session-ref`・`--repo-commit` の値から設定を作る。`--run-id` が無い・形に合わない値は `Err`。
fn parse_base(
    run_id: Option<&str>,
    session_ref: Option<&str>,
    repo_commit: Option<&str>,
) -> Result<Config, ResolutionError> {
    let bad = |_: RecordError| ResolutionError::Usage("invalid value");
    let run_id = run_id.ok_or(ResolutionError::Usage("--run-id is required"))?;
    Ok(Config {
        run_id: measure_perf::record::Id::parse(run_id).map_err(bad)?,
        session_ref: match session_ref {
            Some(v) => measure_perf::record::SessionRef::Session(
                measure_perf::record::Id::parse(v).map_err(bad)?,
            ),
            None => measure_perf::record::SessionRef::NoSession,
        },
        repo_commit: repo_commit
            .map(measure_perf::record::CommitSha::parse)
            .transpose()
            .map_err(bad)?,
    })
}

/// 記録の組み立てに渡す、実行ごとの値。
#[derive(Debug, Clone)]
pub(crate) struct RunValues<'a> {
    /// run の開始。
    pub(crate) started: UtcTime,
    /// run の終了。
    pub(crate) ended: UtcTime,
    /// 測定の直前の断面。
    pub(crate) before: EnvSnapshot,
    /// 測定の直後の断面。
    pub(crate) after: EnvSnapshot,
    /// 測定の結果。
    pub(crate) times: &'a SingleAddGpuTimes,
}

/// 投入の総数が `f32` で正確に数えられる上限（`MAX_LAUNCHES`）以下で、最後の出力の値が総数と一致することを確かめる。
///
/// Metal 側の `check_final_value` と同じ検査で、超過・不一致はどちらも [`GpuError::Value`]。
pub(crate) fn check_launch_total(total: usize, final_value: f32) -> Result<(), GpuError> {
    check_final_value(Some(final_value), total).map_err(|_| GpuError::Value)
}

/// 設定・ビルドの欄・実行ごとの値から、run ごとの記録を作る（device にも時計にも触れない）。
///
/// 欄の値は引数・ビルドの設定・測定の結果・前後の断面から作る（組み立ての中身は試験 `the_record_carries_the_fixed_fields` が示す）。
/// 測定の最後の出力が投入の総数と食い違う・device の名前が記録の形に合わないときは [`GpuError::Value`]。
pub(crate) fn build_record(
    config: &GpuConfig,
    build: &BuildInfo,
    run: &RunValues<'_>,
) -> Result<RunRecord, GpuError> {
    let times = run.times;
    let total = times
        .warmup
        .len()
        .checked_add(times.measured.len())
        .ok_or(GpuError::Value)?;
    check_launch_total(total, times.final_value)?;
    let device_name = DeviceName::parse(&times.device_name).map_err(|_| GpuError::Value)?;
    let submissions = u64::try_from(total).map_err(|_| GpuError::Value)?;
    let counts = SampleCounts {
        cold: 0,
        warmup: times.warmup.len(),
        measured: times.measured.len(),
    };
    let samples = PhaseSamples {
        cold: Vec::new(),
        warmup: to_samples(&times.warmup)?,
        measured: to_samples(&times.measured)?,
    };
    let body = PerfSamplesBody::new(counts, samples, submissions, submissions)
        .map_err(GpuError::Record)?;

    let mut kernel_sha256 = HashTable::new();
    kernel_sha256.insert(
        name(ELEMENTWISE_ADD_ENTRY)?,
        Sha256::parse(&hex(&ELEMENTWISE_SOURCE_SHA256)).map_err(|_| GpuError::Value)?,
    );
    let mut input_sha256 = HashTable::new();
    input_sha256.insert(name("initial")?, sha(&INITIAL_VALUE.to_le_bytes())?);
    input_sha256.insert(name("addend")?, sha(&ADDEND_VALUE.to_le_bytes())?);
    let mut library_versions = VersionTable::new();
    for (lib, version) in LIBRARY_VERSIONS {
        library_versions.insert(
            name(lib)?,
            VersionText::parse(version).map_err(|_| GpuError::Value)?,
        );
    }
    let envelope = Envelope {
        run_id: config.base.run_id.clone(),
        task_ids: vec![RefId::parse(TASK_ID).map_err(GpuError::Record)?],
        behavior_ids: Vec::new(),
        machine_combination: MachineCombination::MetalMacMini,
        machine: Machine::MacMini,
        label: Label::Pending,
        started_utc: run.started.clone(),
        ended_utc: run.ended.clone(),
        session_ref: config.base.session_ref.clone(),
        evidence: Evidence {
            adapter_backend: Some(AdapterBackend::Metal),
            adapter_name: Some(device_name.clone()),
            kernel_sha256: Some(kernel_sha256),
            artifact_sha256: Some(HashTable::new()),
            input_sha256: Some(input_sha256),
            output_sha256: OutputHash::Sha256(sha(&times.final_value.to_le_bytes())?),
        },
        environment: Environment {
            gpu: Some(device_name),
            cpu: Some(config.cpu.clone()),
            os_name: Some(build.os_name),
            os_version: Some(config.os_version.clone()),
            rustc_version: Some(config.rustc_version.clone()),
            repo_commit: config.base.repo_commit.clone(),
            cargo_lock_sha256: Some(build.cargo_lock_sha256.clone()),
            build_profile: Some(build.build_profile),
            feature_set: Some(Vec::new()),
            target_features: Some(build.target_features.clone()),
            shader_compile_options: Some(Vec::new()),
            library_versions: Some(library_versions),
            validation_layers: Some(build.validation_layers),
            backend_env: BackendEnv::Metal {
                xcode_version: Some(config.xcode_version.clone()),
                metal_toolchain: Some(config.metal_toolchain.clone()),
            },
            before: run.before.clone(),
            after: run.after.clone(),
        },
        wgpu_baseline: None,
    };
    RunRecord::new(envelope, Body::PerfSamples(body)).map_err(GpuError::Record)
}

/// probe を待つ時間の上限。超えたら子を止めて [`GpuError::Probe`] にする。
pub(crate) const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

/// `script probe` を固定の `/bin/sh` の包み（親の死を見張る。`process` module の `WATCHER_WRAPPER`）の下で起動し、
/// 標準出力のバイト列を返す。パスと引数は位置パラメータで渡し、シェルの文字列に連結しない。上限は [`PROBE_TIMEOUT`]。
///
/// 相対パスは絶対パスにしてから起動する（`PATH` を探させない）。標準入力・標準エラーは捨てる。
/// 標準出力が [`PROBE_MAX_BYTES`] を超える・読めない・終了コードが 0 でない・起動できない・時間切れ（期限の後の成功を含む）のときは [`GpuError::Probe`]。
pub(crate) fn run_probe(script: &Path) -> Result<Vec<u8>, GpuError> {
    run_probe_within(script, PROBE_TIMEOUT)
}

/// [`run_probe`] の本体。起動から終了までを `timeout` の中で待つ。
///
/// 起動・待ち・時間切れの扱いは [`crate::process::run_bounded`] に従う（独立したプロセスグループで起動し、
/// 時間切れや上限超過ではグループへ `TERM`、[`TERM_GRACE`] の後に `KILL`）。
pub(crate) fn run_probe_within(script: &Path, timeout: Duration) -> Result<Vec<u8>, GpuError> {
    run_probe_with_grace(script, timeout, TERM_GRACE)
}

/// [`run_probe_within`] の、`TERM` から `KILL` までの猶予も引数に取る版（試験が短くするために公開する）。
pub(crate) fn run_probe_with_grace(
    script: &Path,
    timeout: Duration,
    grace: Duration,
) -> Result<Vec<u8>, GpuError> {
    let path = std::path::absolute(script)
        .map_err(|_| GpuError::Probe(RunFailure(FailureStage::Arguments, None)))?;
    run_bounded(&path, &["probe"], timeout, grace, PROBE_MAX_BYTES).map_err(GpuError::Probe)
}

/// 実機の機種名を読むコマンドを、probe と同じ時間の上限とプロセスグループの扱いで流し、標準出力を返す。
pub(crate) fn run_machine_profiler() -> Result<Vec<u8>, GpuError> {
    run_bounded(
        Path::new(PROFILER_PROGRAM),
        &PROFILER_ARGS,
        PROBE_TIMEOUT,
        TERM_GRACE,
        PROFILER_MAX_BYTES,
    )
    .map_err(GpuError::MachineCommand)
}

/// 機種名を読むコマンドの出力から `machine_name` だけを読み、`expected` と完全一致するかを確かめる。
///
/// 読めない出力（JSON でない・`SPHardwareDataType` の先頭が無い・`machine_name` が文字列でない）と不一致は
/// どちらも [`GpuError::Machine`]。出力の中身は誤りにも記録にも出さない。
pub(crate) fn confirm_machine_named(
    read: impl FnOnce() -> Result<Vec<u8>, GpuError>,
    expected: &str,
) -> Result<(), GpuError> {
    let root = jsonread::parse(&read()?).map_err(|_| GpuError::Machine)?;
    let name = root
        .get("SPHardwareDataType")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|h| h.get("machine_name"))
        .and_then(|n| n.as_str())
        .ok_or(GpuError::Machine)?;
    if name == expected {
        Ok(())
    } else {
        Err(GpuError::Machine)
    }
}

/// [`confirm_machine_named`] を記録の機材の名前に当たる機種名で行う。
pub(crate) fn confirm_machine(
    read: impl FnOnce() -> Result<Vec<u8>, GpuError>,
) -> Result<(), GpuError> {
    confirm_machine_named(read, EXPECTED_MACHINE_NAME)
}

/// 壁時計の今の時刻（UNIX 時刻からの経過。秒未満を含む）。実の device で測る経路だけが使う。
#[cfg(target_os = "macos")]
fn wall_now() -> Result<Duration, GpuError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| GpuError::Clock)
}

/// UNIX 時刻からの経過を、秒未満を切り捨てた UTC 時刻にする。
fn utc_of(since_epoch: Duration) -> Result<UtcTime, GpuError> {
    UtcTime::from_unix_secs(since_epoch.as_secs()).map_err(|_| GpuError::Clock)
}

/// 記録の最終の名前（`<run の ID>.json`、1 部品）。
fn record_file_name(config: &GpuConfig) -> std::ffi::OsString {
    std::ffi::OsString::from(format!("{}.json", config.base.run_id.as_str()))
}

/// 記録の書き先（`<out-dir>/<run の ID>.json`。事前確認だけが使う。書くのは固定の後の 1 部品の名前）。
fn record_path(config: &GpuConfig) -> PathBuf {
    config.out_dir.join(record_file_name(config))
}

/// 測る前に、出力先のディレクトリが在り、書く記録のファイルが無いことを確かめる。
///
/// 記録のファイルの有無を調べられないとき（検索権限が無いなど）は [`GpuError::Precheck`]。probe も測定も流さない。
fn precheck(config: &GpuConfig) -> Result<(), GpuError> {
    if !config.out_dir.is_dir() {
        return Err(GpuError::MissingDirectory);
    }
    // 在る（`Ok`）は既存の失敗、無い（`NotFound`）だけ続行、調べられない（権限など）は事前確認の失敗にする。
    match record_path(config).symlink_metadata() {
        Ok(_) => Err(GpuError::FileExists),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(GpuError::Precheck),
    }
}

/// 前後の probe の時刻が測定の区間を挟まないときの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbeTimeFault {
    /// 前または後の probe の時刻が無い（挟むかを確かめられない）。
    Missing,
    /// 前の probe の時刻が測定の開始より後。
    BeforeAfterStart,
    /// 後の probe の時刻が測定の終了より前。
    AfterBeforeEnd,
}

impl fmt::Display for ProbeTimeFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Missing => "probe time is missing",
            Self::BeforeAfterStart => "the before probe is later than the start",
            Self::AfterBeforeEnd => "the after probe is earlier than the end",
        })
    }
}

/// 前の probe の時刻 ≤ 測定の開始 ≤ 測定の終了 ≤ 後の probe の時刻 を、記録と同じ秒の精度で確かめる（等しいのは通る）。
///
/// 外れたら [`GpuError::ProbeTime`]。呼び手（[`run_with`]）は記録を書かずに失敗にする。
/// 開始と終了の前後は [`check_time_order`] が先に見るので、ここは probe との並びだけを見る。
pub(crate) fn check_probes_bracket(
    before: Option<&UtcTime>,
    started: &UtcTime,
    ended: &UtcTime,
    after: Option<&UtcTime>,
) -> Result<(), GpuError> {
    let (Some(before), Some(after)) = (before, after) else {
        return Err(GpuError::ProbeTime(ProbeTimeFault::Missing));
    };
    if before > started {
        return Err(GpuError::ProbeTime(ProbeTimeFault::BeforeAfterStart));
    }
    if after < ended {
        return Err(GpuError::ProbeTime(ProbeTimeFault::AfterBeforeEnd));
    }
    Ok(())
}

/// 測定・probe・壁時計を受けて、記録を 1 回だけ書き、結果の 1 行を `out` に書く。
///
/// 順は、出力先の事前確認、前の probe（失敗なら測らない）、始まりの時刻、測定、終わりの時刻、後の probe、
/// 分解能の算出、記録の組み立て、出力先の固定（`pin`）、記録の書き出し、結果の 1 行の出力（出力へ直に書く）。
/// `pin` は、ほかの子を起動しない公開の直前に 1 回だけ呼ばれ、記録を書く先のディレクトリ（本番は固定した cwd の `.`、試験は実パス）を返す。
/// 固定に失敗したら何も書かない。
/// ファイルを作る前の失敗（事前確認・probe・測定・分解能・記録の組み立てなど）では記録を書かず、ファイルも残らない。
/// 壁時計が戻ったとき（秒未満まで比べる）は [`GpuError::InvalidTime`]。前後の probe の時刻が測定の区間を挟まないとき
/// （秒の精度で `前 <= 開始 <= 終了 <= 後` が成り立たない）は [`GpuError::ProbeTime`]（記録を書かない）。
///
/// 記録を書いた後の失敗は別で、標準出力へ書けない（または flush できない）ときは [`GpuError::Output`]（終了コード 1）を返し、
/// 書いた記録は残る。同じ run の ID で再実行すると、事前確認が [`GpuError::FileExists`] で止める。
pub(crate) fn run_with<P, M, N, F>(
    config: &GpuConfig,
    build: &BuildInfo,
    out: &mut impl Write,
    mut probe: P,
    measure: M,
    mut now: N,
    pin: F,
) -> Result<(), GpuError>
where
    P: FnMut() -> Result<Vec<u8>, GpuError>,
    M: FnOnce() -> Result<SingleAddGpuTimes, ArmError>,
    N: FnMut() -> Result<Duration, GpuError>,
    F: FnOnce() -> Result<PathBuf, GpuError>,
{
    precheck(config)?;
    let before = env_snapshot_from_probe(&probe()?).map_err(GpuError::Snapshot)?;
    let started_at = now()?;
    let times = measure().map_err(GpuError::Measure)?;
    let ended_at = now()?;
    let after = env_snapshot_from_probe(&probe()?).map_err(GpuError::Snapshot)?;
    check_time_order(started_at, ended_at).map_err(|_| GpuError::InvalidTime)?;
    let (started, ended) = (utc_of(started_at)?, utc_of(ended_at)?);
    check_probes_bracket(before.utc.as_ref(), &started, &ended, after.utc.as_ref())?;
    let resolution = resolution_of(&times)?;
    let run = RunValues {
        started,
        ended,
        before,
        after,
        times: &times,
    };
    let record = build_record(config, build, &run)?;
    let mut bytes = record.to_json().map_err(GpuError::Record)?.into_bytes();
    bytes.push(b'\n');
    // 測定と probe が終わり、ほかの子を起動しない。ここで出力先を固定し、以後は 1 部品の相対名だけで書く。
    let base = pin()?;
    write_record(&base, &record_file_name(config), &bytes)?;
    write_summary_json(
        out,
        &config.base,
        &run.started,
        &run.ended,
        CLOCK_GPU,
        &resolution,
    )
    .and_then(|()| out.write_all(b"\n"))
    .and_then(|()| out.flush())
    .map_err(|_| GpuError::Output)
}

/// 記録の 1 ファイルを、固定したディレクトリ `base` の下の 1 部品の名前へ公開する。公開で `AlreadyExists` のときだけ
/// [`GpuError::FileExists`]（記録が既にある）。ほかの失敗は記録の失敗。Unix 以外では何も書かず非対応を返す。
#[cfg(unix)]
fn write_record(base: &Path, name: &std::ffi::OsStr, bytes: &[u8]) -> Result<(), GpuError> {
    publish_new(base, name, bytes).map_err(|e| match e {
        PublishError::Publish(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            GpuError::FileExists
        }
        PublishError::Publish(e) | PublishError::Work(e) => {
            GpuError::Record(RecordError::Io(e.kind()))
        }
        // 公開した名前の身元が書いたファイルと違う（リンクへの差し替え等）。
        PublishError::Mismatch => GpuError::Record(RecordError::Io(std::io::ErrorKind::Other)),
        // 公開した後にディレクトリを同期できなかった（最終の名前は有効な記録として残る）。
        PublishError::Sync(e) => GpuError::Record(RecordError::Io(e.kind())),
    })
}

/// Unix 以外では記録を書かない（測定の経路が無い）。
#[cfg(not(unix))]
fn write_record(_base: &Path, _name: &std::ffi::OsStr, _bytes: &[u8]) -> Result<(), GpuError> {
    Err(GpuError::Unsupported)
}

/// 出力先を [`hold_out_dir`] で確かめて開いたまま保持し、出力先をその実パスに差し替えた設定と、保持したディレクトリを返す。
///
/// 出力先が無いときは [`GpuError::MissingDirectory`]、安全でなければ [`GpuError::OutputDir`]（何も作らない）。
#[cfg(unix)]
fn secure_config(config: &GpuConfig) -> Result<(GpuConfig, SecuredDir), GpuError> {
    match hold_out_dir(&config.out_dir) {
        Ok(dir) => Ok((
            GpuConfig {
                out_dir: dir.real().to_path_buf(),
                ..config.clone()
            },
            dir,
        )),
        Err(None) => Err(GpuError::MissingDirectory),
        Err(Some(fault)) => Err(GpuError::OutputDir(fault)),
    }
}

/// Unix 以外では出力先の安全確認ができないので、何も書かず非対応を返す。
#[cfg(not(unix))]
fn secure_config(_config: &GpuConfig) -> Result<(GpuConfig, SecuredDir), GpuError> {
    Err(GpuError::Unsupported)
}

/// 本番の固定。cwd を検査したディレクトリへ移し、`.` を書き込み先にする（[`SecuredDir::pin`]）。
#[cfg(unix)]
pub(crate) fn pin_real(dir: &SecuredDir) -> Result<PathBuf, GpuError> {
    dir.pin().map_err(GpuError::OutputDir)?;
    Ok(PathBuf::from("."))
}

/// Unix 以外では固定できない。
#[cfg(not(unix))]
pub(crate) fn pin_real(_dir: &SecuredDir) -> Result<PathBuf, GpuError> {
    Err(GpuError::Unsupported)
}

/// bin の手順の順を固定して流す。外へ出る処理は引数で受ける（実行では実物、試験では差し替え）。
///
/// 順は、出力先と記録のファイルの事前確認、ビルドの設定、カーネルのソースの読み込み、機種の確認、
/// [`run_with`]（前の probe、測定、後の probe、記録）。事前確認を先に済ませるので、既存の run の ID では
/// ソースの読み込み・機種の確認・probe のどれも起動せずに [`GpuError::FileExists`] で止まる。
/// 事前確認は [`run_with`] の中にも残る（それ単体で使う口の守りで、読むだけの確認なので重複しても害がない）。
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_steps<S, B, L, C, P, M, N, F>(
    config: &GpuConfig,
    out: &mut impl Write,
    build: B,
    load_source: L,
    confirm: C,
    probe: P,
    measure: M,
    now: N,
    pin: F,
) -> Result<(), GpuError>
where
    B: FnOnce() -> Result<BuildInfo, GpuError>,
    L: FnOnce() -> Result<S, GpuError>,
    C: FnOnce() -> Result<(), GpuError>,
    P: FnMut() -> Result<Vec<u8>, GpuError>,
    M: FnOnce(&S) -> Result<SingleAddGpuTimes, ArmError>,
    N: FnMut() -> Result<Duration, GpuError>,
    F: FnOnce(&SecuredDir) -> Result<PathBuf, GpuError>,
{
    // 何かを書く前に、出力先を実パスにして安全を確かめ、最後のディレクトリを開いて bin の終わりまで保持する。
    // 以降の事前確認はその実パスで行い、書くのは公開の直前の固定（`pin`）の後。
    // 相対のパスの引数（probe・カーネルのソースなど）は、固定の前に使い終わる（ソースの読み込み・probe はここと
    // `run_with` の固定の前）。固定の後に開く相対のパスは無い。
    let (secured, dir) = secure_config(config)?;
    let config = &secured;
    precheck(config)?;
    let build = build()?;
    let source = load_source()?;
    confirm()?;
    run_with(
        config,
        &build,
        out,
        probe,
        || measure(&source),
        now,
        || pin(&dir),
    )
}

/// 実の device で測る。macOS だけ。ソースは device を作る前に固定の sha256 と照らす。
#[cfg(target_os = "macos")]
fn run_device(config: &GpuConfig, out: &mut impl Write) -> Result<(), GpuError> {
    use measure_metal_gemm_arm::run_single_element_add_gpu_times;
    use measure_metal_gemm_arm::source::load_source_against;
    run_steps(
        config,
        out,
        || BuildInfo::current(config.base.repo_commit.as_ref().map_or("", |c| c.as_str())),
        || {
            load_source_against(&config.kernel_source, &ELEMENTWISE_SOURCE_SHA256)
                .map_err(|_| GpuError::Source)
        },
        || confirm_machine(run_machine_profiler),
        || run_probe(&config.probe_script),
        |source: &String| run_single_element_add_gpu_times(source, GPU_WARMUP, GPU_MEASURED),
        wall_now,
        pin_real,
    )
}

/// macOS 以外では測らず、明示の失敗にする。
#[cfg(not(target_os = "macos"))]
fn run_device(_config: &GpuConfig, _out: &mut impl Write) -> Result<(), GpuError> {
    Err(GpuError::Unsupported)
}

/// bin `gpu-resolution` の本体。引数（プログラム名を除く）を解析して測り、終了コードを返す。
///
/// 成功は 0。失敗は [`report_error`] で `err` に `error: <文言>` の 1 行を書き、[`GpuError::exit_code`]
/// （引数の誤りは 2、ほかは 1）を返す。
pub(crate) fn run_main<I>(args: I, out: &mut impl Write, err: &mut impl Write) -> u8
where
    I: IntoIterator<Item = OsString>,
    I::IntoIter: ExactSizeIterator,
{
    match args_from_os(args)
        .map_err(GpuError::from)
        .and_then(|args| parse_gpu_args(&args))
        .and_then(|config| run_device(&config, out))
    {
        Ok(()) => 0,
        Err(e) => report_gpu_error(err, &e),
    }
}

/// 失敗を `err` へ書き、終了コードを返す。段があれば先に [`report_failed_stage`] の 1〜2 行、続けて [`report_error`] の `error: <文言>`。
///
/// どちらも書けない・flush できないときも、終了コードは [`GpuError::exit_code`] のまま（診断の出力の失敗で変えない）。
pub(crate) fn report_gpu_error(err: &mut impl Write, error: &GpuError) -> u8 {
    report_failed_stage(err, error);
    report_error(err, error, error.exit_code())
}

/// 子の起動・待ちが失敗した段があれば、`process stage: <段>` の 1 行を `err` に書いて flush する。止める段の後始末で
/// 確かめられなかったこと（グループへの `KILL` を送れなかった・直下の子を回収できなかった）があれば、続けて
/// `process cleanup: <種類>` の 1 行を書く（落ちた段は元のまま）。
///
/// 固定の語だけで、環境の値・出力の中身・パスは含まない。書けない・flush できないときも何もしない
/// （診断の出力の失敗で終了コードを変えない。[`report_error`] と同じ扱い）。標準出力の契約は変えない。
fn report_failed_stage(err: &mut impl Write, error: &GpuError) {
    if let Some(RunFailure(stage, cleanup)) = error.process_failure() {
        let _ = writeln!(err, "process stage: {stage:?}").and_then(|()| err.flush());
        if let Some(cleanup) = cleanup {
            let _ = writeln!(err, "process cleanup: {cleanup:?}").and_then(|()| err.flush());
        }
    }
}

#[cfg(test)]
mod json_string_tests {
    use super::write_json_string;

    /// 固定の期待のバイト列で、集約したエスケープの規則と同じ出力になることを確かめる。
    #[test]
    fn json_strings_are_written_with_the_expected_bytes() {
        for (s, want) in [
            ("", "\"\""),
            ("gpu-clock", "\"gpu-clock\""),
            (
                "q\"b\\s\n\r\t\u{1}\u{7f}",
                "\"q\\\"b\\\\s\\n\\r\\t\\u0001\\u007f\"",
            ),
            ("\u{e9}\u{1f600}", "\"\\u00e9\\ud83d\\ude00\""),
        ] {
            let mut got = Vec::new();
            write_json_string(&mut got, s).unwrap();
            assert_eq!(got, want.as_bytes(), "input {s:?}");
        }
    }
}
