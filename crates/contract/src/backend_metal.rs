//! Metal の背後実装（下-1）。`backend-metal` feature で有効になる。
//!
//! この背後実装の `unsafe` / FFI はこのモジュールに閉じ込め、外へは safe な API だけを出す。
//! macOS のときだけ、既定の device の取得（`DeviceProvider::request`）・診断・バッファの確保と読み書き・
//! 投入の窓口（`Device::queue`）・compute の口（`Device::compute()`。`ComputeOps` の `create_pipeline` へ届く）を持つ
//! （TASK-158・TASK-265・TASK-592 のポインタ）。
//! macOS 以外（Linux・wasm32）では、feature を付けても実装は空のままで、公開の項目を持たない
//! （device に触らない純粋な検査の関数だけが、この段の試験のために置かれている）。
//! Objective-C のバインディングは `objc2` 系の 4 crate（macOS 向けにだけ宣言。承認の記録は `deps-approved.toml`）。
//!
//! feature `graphics` の下では、`Profile::Graphics` で作った device の `Device::graphics()` が描画先の作成の 2 つ
//! （`create_offscreen_target`・`create_offscreen_target_with_depth`）を持つ（TASK-377 のポインタ）。`ComputeOnly` の device では `None`。
//! 2 つとも、ロストの後は、幅・高さを照らす前に、呼んだ時点の `generation()` を載せた `DeviceLost` を返し、描画先の表を変えない（TASK-382 のポインタ）。
//! 同じ口の `create_render_pipeline`・`create_render_pipeline_with_depth` は、頂点とフラグメントの MSL から描画のパイプライン状態を作り、
//! 色・深度の形式と `layout` の写しと一緒に、compute と番号を分け合う表に置く（TASK-842 のポインタ）。描画の記録の操作と投入は `Unsupported` を返すので、作ったパイプラインは走らない。
//! `create_render_encoder` は、色の描画先を表から引いて照らし、command buffer と render encoder を作って記録先の表に置く（TASK-843 のポインタ）。投入はしない。
//! `create_render_encoder_with_depth` は、色と深度の描画先を引いて照らし、深度の添え物と depth-stencil 状態を設定した記録先を同じ表に置く。
//!
//! macOS のとき公開するのは `MetalDeviceProvider` で、feature `fault-injection` の下では加えて、差し込みの provider
//! （`MetalDefaultDeviceNoneProvider`・`MetalCommandQueueNoneProvider`）と、`request` の呼び出しの数を読む
//! `request_call_count` も公開する。device の型 `MetalDevice` は非公開で、上・下-2 は
//! `request` が返す `Box<dyn Device>` 越しに使う。
//!
//! `dispatch_ex`・`copy_buffer_to_buffer`・`clear_buffer`（TASK-610 のポインタ）は検査に通った引数を、記録先ごとの表に
//! plain な値として積む。投入（`submit`・`submit_many`）は、記録したバッファが投入の時にまだ有効なことを全件確かめ、
//! コマンドバッファを 1 つ作り、記録の順に、続く dispatch は compute encoder、続くコピー・クリアは blit encoder に
//! 1 つずつ開いて積み、確定する。dispatch の束縛、コピーの元と先、クリアの対象の各バッファは、使っている投入の組
//! （`InFlightUses`）に、払い出した通し番号を確定の前に足す（確かめと登録は同じ錠の中）。待ちセマフォは持たない。
//! 読み書きの `unsafe` ブロックの同期の根拠は、そのバッファを使った投入がすべて完了していることを確かめてからコピーすることに置く。
//! 投入が通し番号の順に終わることは前提にしない。
//! ロストは、feature `fault-injection` の模擬（`FaultHooks::simulate_device_lost`）と、どのビルドにもある実際のロストの
//! 検出（TASK-192 のポインタ）の 2 つの経路で起きる。検出は、`Error` で終わったコマンドバッファのエラーの値が
//! `DEVICE_LOSS_CODES` の 4 つのどれかのときに、理由 `DeviceLostReason::Unknown` でロストへ移す。
//! ほかの値と値の無い失敗は、ロストへ移さない（今までどおりの失敗）。
//! 通知先の登録（`DeviceLostNotify`）は feature `fault-injection` の下だけにある。
//! 模擬のロスト済みの device では、`allocate`・`upload`・`download_*`・`dispatch_ex`・`dispatch_checked`・コピー・クリア・
//! `submit`・`submit_many`・`wait_blocking` は、ほかの照らしより前に、呼んだ時点の `generation()` を載せた `DeviceLost` を返し、
//! `poll`・`poll_ex` は `Lost` を返す（TASK-186）。検出でロストへ移った device も同じ値を返す。
//!
//! 模擬のロストの後は、`create_pipeline` も、入力を照らす前に、呼んだ時点の `generation()` を載せた `DeviceLost` を返し、
//! パイプラインの表を変えない。`Device::compute` から呼んでも、引数の宣言が合う `create_pipeline_checked`・要求の宣言が空の
//! `create_pipeline_with_requirements` から呼んでも同じ。検出でロストへ移った後の `create_pipeline` も、入力を照らす前に同じ値を返す。
//! feature `artifact-inspection` のビルドの `compile_and_write_binary_archive`・`create_pipeline_from_archive_path`・
//! `create_pipeline_checked_from_archive_path`・`create_pipeline_checked_from_metallib` も、模擬のロストの後は、パスを照らす前に同じ値を返し、パイプラインの表を変えない。
//! 模擬のロストは、理由に `Unknown`・`ValidationError` のどちらを指定してもその理由で通知し、検出のロストは `Unknown` で
//! 通知し、どちらも検証の報告の受け口に登録した関数を呼ばない（TASK-557）。
//!
//! feature `fault-injection` のビルドでは、`FaultHooks::arm_gate` が、次に確定する投入の先頭に門の待ち（共有の event の
//! 値の待ち）を積む門を仕込み、`open_gate`・device の `Drop`・`Device::destroy` が積んだ門を全部開ける（TASK-319 のポインタ）。
//! 積んだ門は、積んでから 500 ms が過ぎると門の上限の見張りのスレッドが開ける。このスレッドは門の錠と event だけに触り、
//! バッファ・投入済みの表・callback には触らない。門は投入の完了を遅らせるだけで、`free` の保留・読み書きの照らし・回収は、
//! そのバッファを使った投入の完了の状態で決まる。
//!
//! 製品のビルドでは、記録のある投入は `Unsupported` で拒む（`DISPATCH_EXECUTION_ENABLED`）。カーネルが触る範囲の保証が
//! 入るまで、safe な経路から任意の MSL を走らせない。積み込みの形は単体試験のビルドだけが確かめる。
//!
//! `free` は、表から外したバッファを使った投入が 1 つでも終わっていなければ解放の保留の一覧に置き、
//! ゼロ化も再利用の一覧（pool）への回しもしない。終わったら（完了か失敗）、全バイトを 0 にしてから
//! 同じ `byte_len` の pool へ回す（上限を超える分は解放する）。再利用された `allocate` の利用者に以前の内容は見えない。
//! pool に入ったバッファは、device の Drop まで保持される（合計の上限は 64 MiB）。
//! 保留の一覧のバッファは、device の Drop ではゼロ化せずに落とす。
//!
//! `MemoryOps::pending_release_count` は、解放の保留の一覧にあるバッファの数を `Some` で返す。1 つの投入が参照する
//! バッファも 1 つずつ数え、回収の点で一覧から外れるまで数え、数を読むだけでは一覧から外さない（TASK-320）。
//!
//! `MetalDevice` は Objective-C のオブジェクトを持つので `Send`・`Sync` ではない（`unsafe impl` は足さない）。
//! `create_pipeline`（TASK-773 のポインタ。`Device::compute()` から届く）は MSL のソースから compute パイプライン状態を作り、パイプラインの表に
//! `layout` の写しと一緒に置く。コンパイルのオプション付きの 2 つの入力も受け付ける（TASK-774 のポインタ）。function constant の設定の `unsafe` ブロックは 1 つで、記録とは関係しない。
//! `create_pipeline` の MSL のコンパイルの手順は `compile_function` にあり、`reflect_function` は同じ手順で作った関数から reflection 付きでパイプライン状態を作って、引数の数とバッファの引数ごとの slot・バイト長・型を取り出す（TASK-493 のポインタ）。
//! キャッシュキーの口（`pipeline_cache_key`。TASK-501 のポインタ）は MSL の 4 つの入力でキーを返し、パイプラインを作らない。
//! 投入済みの表は device の錠の中に置き、記録先の後始末の hook は記録先の表だけを握る。
//! `on_complete` の登録の表は投入済みの表と同じ錠の中に置き、callback は錠を放してから呼ぶ。
//! `dispatch_checked`（TASK-436 のポインタ）は、束縛のハンドルを表の項目と照らし、バッファの実際の長さと `limits()` の上限で引数の宣言を照らしてから `dispatch_ex` に委ねる。
//! 駆動は `submit`・`submit_many`・`poll`・`poll_ex`・`wait_blocking`・`allocate` の中で行い、待ちのスレッドは持たない。
//! device の `Drop` は、開いている記録先の記録を投入せずに捨て、投入済みの列を全部待ってから、残りの完了の callback を呼び、欄を解放する（TASK-189 のポインタ）。
//! `Device::destroy` を上書きし、完了の callback を `Lost` で呼び切ってから投入済みの列を全部待ち、`fault-injection` のビルドではロストの通知を `Destroyed` で 1 回呼んでから解放する（TASK-189 のポインタ）。
//! 能力の表の Vulkan 専用の 4 機能（`FEATURE_VULKAN_EXTERNAL_MEMORY_FD`・`FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32`・
//! `FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF`・`FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING`）の行は、捕捉した値を読まずに
//! `Unsupported`・`NoApi`・根拠なしを返す（TASK-1226 のポインタ）。
//! feature `artifact-inspection` のビルドでは `Device::artifact_hooks()` が `ArtifactHooks` の実装（binary archive の書き出しと読み込み、metallib からのパイプラインの生成）を返す（TASK-492 のポインタ）。

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use fandhe_silicon_core::capability::Capabilities;
use fandhe_silicon_core::capability::{
    BackendKind, CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_requirement::{
    Requirement, check_requirements, merge_requirements,
};
use fandhe_silicon_core::capability_table::{
    FeatureRow, UNLISTED_FEATURE_QUERY, find_row, query_from_table,
};
use fandhe_silicon_core::device_lost::LostCallback;
use fandhe_silicon_core::error::DeviceLostReason;
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError};
use fandhe_silicon_core::execution::BindingLayout;
use fandhe_silicon_core::execution::{
    __BackendSharedEncoderCloser, CacheKey, DType, FunctionConstant, FunctionConstantValue,
    GpuTiming, ImportedSemaphoreHandle, MslFloatFunctions, MslMathMode, OperandBinding,
    OperandConstant, OperandSpec, PipelineInput, SubmitToken, validate_dispatch_operands,
};
use fandhe_silicon_core::execution::{QUERY_SIZE, validate_query_set_count};
use fandhe_silicon_core::feature_key::{
    FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX, FEATURE_MAPPABLE_PRIMARY_BUFFERS, FEATURE_SHADER_F16,
    FEATURE_SHADER_FLOAT32_ATOMIC, FEATURE_SUBGROUP, FEATURE_SUBGROUP_BARRIER, FEATURE_SURFACE,
    FEATURE_TEXTURE_COMPRESSION_ASTC_HDR, FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF,
    FEATURE_VULKAN_EXTERNAL_MEMORY_FD, FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32,
    FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING,
};
use fandhe_silicon_core::hash::sha256_u64;
use fandhe_silicon_core::memory::{
    BufferUsage, UsageRole, validate_buffer_range, validate_usage_for_role,
};
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QueryType};
#[cfg(feature = "graphics")]
use fandhe_silicon_core::render_target::RenderTargetHandle;
#[cfg(feature = "graphics")]
use fandhe_silicon_core::texture::{
    TextureDescriptor, TextureDimension, TextureUsage, validate_texture_descriptor,
};
#[cfg(feature = "graphics")]
use fandhe_silicon_core::texture_format::TextureFormat;

/// 部分範囲 `[offset, offset + len)` を確保長 `allocation_len` に照らし、ホストの `usize` の組にして返す。
///
/// `upload` の宛先と `download_*` の元が共有する。終端の `u64` のあふれと確保長の超過は共通の
/// `validate_buffer_range` が `InvalidArgument` で拒む。検査を通った後でも `usize` に収まらない値は、
/// 切り詰めずに `InvalidArgument` で返す。device に触らず、バッファの内容も変えない。
/// `usize` が 64 bit 以上の環境では `u64` の値は必ず収まるので、この分岐は試験では通らない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn host_range(offset: u64, len: u64, allocation_len: u64) -> Result<(usize, usize), ContractError> {
    validate_buffer_range(offset, len, allocation_len)?;
    match (usize::try_from(offset), usize::try_from(len)) {
        (Ok(offset), Ok(len)) => Ok((offset, len)),
        _ => Err(ContractError::InvalidArgument(
            "buffer range does not fit usize".into(),
        )),
    }
}

/// `upload` の宛先と `download_*` の元を、記録した用途・使用中・範囲の順に照らす。
///
/// 用途は `validate_usage_for_role` に委ね、拒否の文言の先頭に操作の名前 `op` を付けた
/// `InvalidArgument` にして返す（ほかの失敗はそのまま返す）。用途を通ったあと、`in_use` なら
/// 使用中の `InvalidArgument` を返し、最後に `host_range` で範囲を照らして `usize` の組にする。
/// 長さ 0 の入力も同じ順で照らす。device に触らず、バッファの内容も変えない。
///
/// 使用中の判定 `in_use` は、用途を通ったときにだけ 1 度呼ぶ。投入の完了状態の問い合わせ
/// （`MTLCommandBuffer::status()` に届くもの）を、用途で拒む入力で呼ばないための遅らせた形。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn usage_access_range(
    op: &'static str,
    role: UsageRole,
    recorded: BufferUsage,
    in_use: impl FnOnce() -> bool,
    offset: u64,
    len: u64,
    allocation_len: u64,
) -> Result<(usize, usize), ContractError> {
    match validate_usage_for_role(recorded, role) {
        Ok(()) => {}
        Err(ContractError::InvalidArgument(msg)) => {
            return Err(ContractError::InvalidArgument(format!("{op}: {msg}")));
        }
        Err(other) => return Err(other),
    }
    if in_use() {
        return Err(ContractError::InvalidArgument(
            "buffer is in use by an unfinished submission".into(),
        ));
    }
    host_range(offset, len, allocation_len)
}

/// 源から次の値を取る。あふれたら `None` を返し、源は動かさない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn take_next(counter: &AtomicU64) -> Option<u64> {
    // toolchain の版に依らず警告の出ない、比較交換のループで払い出す。
    let mut current = counter.load(Ordering::Relaxed);
    loop {
        let next = current.checked_add(1)?;
        match counter.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return Some(current),
            Err(actual) => current = actual,
        }
    }
}

/// `create_pipeline` が受け付ける入力から取り出した、ソース・入口名・function constant の並び・
/// 特殊化の入力（`MslSpecialized`）だったか。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
type AcceptedPipelineInput<'a> = (&'a str, &'a str, &'a [FunctionConstant], bool);

/// `create_pipeline` の入力を分類する。device にも Metal の API にも触らない。
///
/// `Msl`・`MslSpecialized`・`MslWithOptions`・`MslSpecializedWithOptions` は取り出して返す
/// （`Msl`・`MslWithOptions` の function constant は空の並びで、末尾は `false`。
/// `MslSpecialized`・`MslSpecializedWithOptions` は並びが空でも末尾が `true`）。
/// WGSL は、この背後実装が提供しない操作として `Unsupported` にする。
/// ほかの言語の成果物は `ArtifactRejected { kind: "unsupported-input", .. }` にし、理由に受け取った
/// variant 名と受け付ける variant を英語で載せる。`PipelineInput` は `#[non_exhaustive]` なので、
/// 知らない variant も `Unsupported` にする（fail-closed）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn classify_pipeline_input<'a>(
    input: &PipelineInput<'a>,
) -> Result<AcceptedPipelineInput<'a>, ContractError> {
    let unsupported = || ContractError::Unsupported {
        op: "create_pipeline",
        backend: BackendKind::Metal,
    };
    let rejected = |variant: &str| ContractError::ArtifactRejected {
        kind: "unsupported-input",
        reason: format!(
            "pipeline input {variant} is not accepted by the Metal backend; accepted inputs are Msl, MslSpecialized, MslWithOptions and MslSpecializedWithOptions"
        ),
    };
    match input {
        PipelineInput::Msl {
            source,
            entry_point,
        } => Ok((source, entry_point, &[], false)),
        PipelineInput::MslSpecialized {
            source,
            entry_point,
            function_constants,
        } => Ok((source, entry_point, function_constants, true)),
        PipelineInput::MslWithOptions {
            source,
            entry_point,
            ..
        } => Ok((source, entry_point, &[], false)),
        PipelineInput::MslSpecializedWithOptions {
            source,
            entry_point,
            function_constants,
            ..
        } => Ok((source, entry_point, function_constants, true)),
        PipelineInput::Wgsl { .. } => Err(unsupported()),
        PipelineInput::SpirV { .. } => Err(rejected("SpirV")),
        PipelineInput::CudaC { .. } => Err(rejected("CudaC")),
        PipelineInput::Ptx { .. } => Err(rejected("Ptx")),
        PipelineInput::Dxil { .. } => Err(rejected("Dxil")),
        _ => Err(unsupported()),
    }
}

/// `create_pipeline` の入力から読んだ、ライブラリのコンパイルのオプションに設定するもの。
///
/// 既定値（どちらも `false`）は「オプションを設定せず既定のオプションでコンパイルする」を表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct CompilePlan {
    /// 数学モードを `Safe` に設定する。
    safe_math: bool,
    /// 関数の精度を `Precise` に設定する。
    precise_functions: bool,
}

/// 入力から [`CompilePlan`] を読む。device にも Metal の API にも触らない。
///
/// `MslWithOptions` は数学モードだけ、`MslSpecializedWithOptions` は数学モードと関数の精度を読む。
/// ほかの入力は既定値を返す。`MslMathMode`・`MslFloatFunctions` の知らない値は `Unsupported`
/// （fail-closed。外の crate から知らない値は作れないので試験では通らない）。
/// `create_pipeline` から、入力の分類の次に呼ばれる。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn compile_plan(input: &PipelineInput<'_>) -> Result<CompilePlan, ContractError> {
    let unsupported = || ContractError::Unsupported {
        op: "create_pipeline",
        backend: BackendKind::Metal,
    };
    let safe = |mode: &MslMathMode| match mode {
        MslMathMode::Safe => Ok(true),
        MslMathMode::Fast => Ok(false),
        _ => Err(unsupported()),
    };
    match input {
        PipelineInput::MslWithOptions { math_mode, .. } => Ok(CompilePlan {
            safe_math: safe(math_mode)?,
            precise_functions: false,
        }),
        PipelineInput::MslSpecializedWithOptions {
            math_mode,
            float_functions,
            ..
        } => Ok(CompilePlan {
            safe_math: safe(math_mode)?,
            precise_functions: match float_functions {
                MslFloatFunctions::Precise => true,
                MslFloatFunctions::Fast => false,
                _ => return Err(unsupported()),
            },
        }),
        _ => Ok(CompilePlan::default()),
    }
}

/// `pipeline_cache_key` の `compiler_version`・`driver_version` に入れる値。
///
/// OS の版の文字列と device 名を NUL（`\0`）でつないだ文字列の `sha256_u64`。device にも Metal の API にも触らない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn cache_key_version(os_version: &str, device_name: &str) -> u64 {
    sha256_u64(format!("{os_version}\0{device_name}").as_bytes())
}

/// 数学モードの語。知らない値（`#[non_exhaustive]`）は `None`。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn math_mode_word(mode: MslMathMode) -> Option<&'static str> {
    match mode {
        MslMathMode::Safe => Some("Safe"),
        MslMathMode::Fast => Some("Fast"),
        _ => None,
    }
}

/// 浮動小数点の関数の精度の語。知らない値（`#[non_exhaustive]`）は `None`。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn float_functions_word(functions: MslFloatFunctions) -> Option<&'static str> {
    match functions {
        MslFloatFunctions::Fast => Some("Fast"),
        MslFloatFunctions::Precise => Some("Precise"),
        _ => None,
    }
}

/// `entry=<入口名>` に、function constant ごとに `;idx=<番号>:U32(<値>)` か `;idx=<番号>:Bool(<値>)` を
/// 渡された順に続けた文字列。知らない値の型（`#[non_exhaustive]`）を含むと `None`。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn specialization_tag(entry_point: &str, constants: &[FunctionConstant]) -> Option<String> {
    let mut tag = format!("entry={entry_point}");
    for c in constants {
        let value = match c.value {
            FunctionConstantValue::U32(v) => format!("U32({v})"),
            FunctionConstantValue::Bool(b) => format!("Bool({b})"),
            _ => return None,
        };
        tag.push_str(&format!(";idx={}:{value}", c.index));
    }
    Some(tag)
}

/// `pipeline_cache_key` のキーを組み立てる。device にも Metal の API にも触らない。
///
/// MSL の 4 つの入力（`Msl`・`MslSpecialized`・`MslWithOptions`・`MslSpecializedWithOptions`）で `Some` を返し、
/// ほかの入力と、知らない数学モード・関数の精度・定数の値の型を含む入力は `None` を返す。
/// `compiler_id` は `"metal"`、`target` は `"metal-msl"`、`source_hash` はソースの `sha256_u64`。
/// `options_hash` は、`Msl`・`MslSpecialized` が `fast-math(default)`、`MslWithOptions` が `math_mode=<語>`、
/// `MslSpecializedWithOptions` が `math_mode=<語>;float_functions=<語>` の `sha256_u64`。
/// `specialization_hash` は `specialization_tag` の `sha256_u64`。`compiler_version` と `driver_version` は
/// どちらも `version`（`cache_key_version` の値）。`bounds_checked` は引数の値。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn metal_cache_key(
    input: &PipelineInput<'_>,
    bounds_checked: bool,
    version: u64,
) -> Option<CacheKey> {
    let (source, options, specialization) = match input {
        PipelineInput::Msl {
            source,
            entry_point,
        } => (
            *source,
            "fast-math(default)".to_string(),
            specialization_tag(entry_point, &[])?,
        ),
        PipelineInput::MslSpecialized {
            source,
            entry_point,
            function_constants,
        } => (
            *source,
            "fast-math(default)".to_string(),
            specialization_tag(entry_point, function_constants)?,
        ),
        PipelineInput::MslWithOptions {
            source,
            entry_point,
            math_mode,
        } => (
            *source,
            format!("math_mode={}", math_mode_word(*math_mode)?),
            specialization_tag(entry_point, &[])?,
        ),
        PipelineInput::MslSpecializedWithOptions {
            source,
            entry_point,
            function_constants,
            math_mode,
            float_functions,
        } => (
            *source,
            format!(
                "math_mode={};float_functions={}",
                math_mode_word(*math_mode)?,
                float_functions_word(*float_functions)?
            ),
            specialization_tag(entry_point, function_constants)?,
        ),
        _ => return None,
    };
    Some(CacheKey {
        source_hash: sha256_u64(source.as_bytes()),
        compiler_id: "metal",
        compiler_version: version,
        target: "metal-msl",
        options_hash: sha256_u64(options.as_bytes()),
        bounds_checked,
        specialization_hash: sha256_u64(specialization.as_bytes()),
        driver_version: Some(version),
    })
}

/// `layout.slots` に同じ番号が 2 つ以上あれば `InvalidArgument`（重複した最初の番号を載せる）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_unique_slots(slots: &[u32]) -> Result<(), ContractError> {
    let mut seen = HashSet::new();
    for slot in slots {
        if !seen.insert(*slot) {
            return Err(ContractError::InvalidArgument(format!(
                "duplicate slot in binding layout: {slot}"
            )));
        }
    }
    Ok(())
}

/// dispatch の束縛・定数の slot と、共有メモリの index の上限（含む）。これを超える番号は拒否する。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAX_DISPATCH_SLOT: u32 = 30;

/// 定数 1 件の bytes の長さの上限（含む）。これを超えるものは拒否する。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAX_CONSTANT_BYTES: usize = 4096;

/// 1 回の dispatch が渡す定数の bytes の長さの合計の上限（含む）。device や Apple の family の取得の可否に依らず一定で、
/// 純粋な関数として持つ（CUDA の背後実装の `max_immediate_size` と同じ形）。`check_dispatch_args` が合計を照らす。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn max_constant_total_bytes() -> usize {
    4096
}

/// 定数の長さの列の合計を `checked_add` で数え、`max_constant_total_bytes` を超える・桁あふれするものを
/// `InvalidArgument` で拒む。1 件ごとの検査は呼び手が先に済ませる。副作用は持たない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_constant_total(lens: impl IntoIterator<Item = usize>) -> Result<(), ContractError> {
    let mut total = 0_usize;
    for len in lens {
        total = total
            .checked_add(len)
            .ok_or_else(|| ContractError::InvalidArgument("constants total overflows".into()))?;
    }
    let max = max_constant_total_bytes();
    if total > max {
        return Err(ContractError::InvalidArgument(format!(
            "constants total {total} bytes exceeds the limit of {max} bytes"
        )));
    }
    Ok(())
}

/// 共有メモリ 1 件の長さの倍数。この倍数でない長さは拒否する。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const THREADGROUP_MEMORY_ALIGN: u32 = 16;

/// 束縛のバッファの offset の倍数。`setBuffer_offset_atIndex` の offset の整列条件で、この倍数でない
/// offset は記録の前に拒否する。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const BUFFER_OFFSET_ALIGN: u64 = 4;

/// `check_dispatch_args` に渡す束縛 1 件の値（slot・offset・バッファの確保の長さ）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy)]
struct BindingArg {
    slot: u32,
    offset: u64,
    buffer_len: u64,
}

/// `check_dispatch_args` に渡す定数 1 件の値（slot・bytes の長さ）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy)]
struct ConstantArg {
    slot: u32,
    len: usize,
}

/// `check_dispatch_args` に渡す共有メモリ 1 件の値（index・bytes）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy)]
struct ThreadgroupArg {
    index: u32,
    bytes: u32,
}

/// `check_dispatch_args` の入力。device とパイプラインから読んだ値を plain な型で持つ。
///
/// `MetalDevice::dispatch_ex` が表の照合の後に組み立てる。Objective-C の型を持たないので、どの OS でも試験できる。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy)]
struct DispatchArgs<'a> {
    dispatch_dims: [u32; 3],
    threads_per_threadgroup: [u32; 3],
    bindings: &'a [BindingArg],
    constants: &'a [ConstantArg],
    threadgroup_memory: &'a [ThreadgroupArg],
    layout_slots: &'a [u32],
    pipeline_max_total_threads: u64,
    pipeline_static_threadgroup_memory: u64,
    device_max_threadgroup_memory: u64,
    device_max_threads_per_threadgroup: [u64; 3],
    max_dispatch_dims: [u32; 3],
}

/// dispatch の引数を記録の前に検査する。最初に当たった項目を `InvalidArgument` で返し、副作用は持たない。
///
/// 順は、`dispatch_dims`、`threads_per_threadgroup`、slot、束縛の offset（長さ、4 の倍数の順）、定数（1 件ごと、合計の順）、共有メモリ。
/// 足し算・掛け算は `checked_*` で行い、あふれも拒否する。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_dispatch_args(args: &DispatchArgs<'_>) -> Result<(), ContractError> {
    let invalid = |msg: String| Err(ContractError::InvalidArgument(msg));

    if args.dispatch_dims.contains(&0) {
        return invalid("dispatch_dims contains zero".into());
    }
    if args
        .dispatch_dims
        .iter()
        .zip(args.max_dispatch_dims)
        .any(|(dim, max)| *dim > max)
    {
        return invalid("dispatch_dims exceeds the limit".into());
    }

    if args.threads_per_threadgroup.contains(&0) {
        return invalid("threads_per_threadgroup contains zero".into());
    }
    if args
        .threads_per_threadgroup
        .iter()
        .zip(args.device_max_threads_per_threadgroup)
        .any(|(threads, max)| u64::from(*threads) > max)
    {
        return invalid("threads_per_threadgroup exceeds the device limit".into());
    }
    let total = args
        .threads_per_threadgroup
        .iter()
        .try_fold(1_u64, |acc, t| acc.checked_mul(u64::from(*t)));
    match total {
        Some(total) if total <= args.pipeline_max_total_threads => {}
        _ => return invalid("threads_per_threadgroup exceeds the pipeline thread limit".into()),
    }

    let mut used = HashSet::new();
    let slots = args
        .bindings
        .iter()
        .map(|b| b.slot)
        .chain(args.constants.iter().map(|c| c.slot));
    for slot in slots {
        if slot > MAX_DISPATCH_SLOT {
            return invalid(format!("slot {slot} exceeds the maximum slot"));
        }
        if !used.insert(slot) {
            return invalid(format!("duplicate slot in dispatch: {slot}"));
        }
        if !args.layout_slots.contains(&slot) {
            return invalid(format!("slot {slot} is not in the binding layout"));
        }
    }
    if let Some(slot) = args.layout_slots.iter().find(|s| !used.contains(s)) {
        return invalid(format!("slot {slot} of the binding layout is not provided"));
    }

    if let Some(b) = args.bindings.iter().find(|b| b.offset > b.buffer_len) {
        return invalid(format!(
            "binding slot {} offset exceeds the buffer length",
            b.slot
        ));
    }
    if let Some(b) = args
        .bindings
        .iter()
        .find(|b| b.offset % BUFFER_OFFSET_ALIGN != 0)
    {
        return invalid(format!(
            "binding slot {} offset is not a multiple of {BUFFER_OFFSET_ALIGN}",
            b.slot
        ));
    }

    for c in args.constants {
        if c.len == 0 {
            return invalid(format!("constant slot {} is empty", c.slot));
        }
        if c.len > MAX_CONSTANT_BYTES {
            return invalid(format!(
                "constant slot {} exceeds the maximum length",
                c.slot
            ));
        }
    }
    check_constant_total(args.constants.iter().map(|c| c.len))?;

    let mut seen = HashSet::new();
    let mut total = args.pipeline_static_threadgroup_memory;
    for t in args.threadgroup_memory {
        if t.index > MAX_DISPATCH_SLOT {
            return invalid(format!(
                "threadgroup memory index {} exceeds the maximum index",
                t.index
            ));
        }
        if !seen.insert(t.index) {
            return invalid(format!("duplicate threadgroup memory index: {}", t.index));
        }
        if t.bytes % THREADGROUP_MEMORY_ALIGN != 0 {
            return invalid(format!(
                "threadgroup memory index {} length is not a multiple of {THREADGROUP_MEMORY_ALIGN}",
                t.index
            ));
        }
        total = match total.checked_add(u64::from(t.bytes)) {
            Some(total) => total,
            None => return invalid("threadgroup memory total overflows".into()),
        };
    }
    if total > args.device_max_threadgroup_memory {
        return invalid("threadgroup memory exceeds the device limit".into());
    }
    Ok(())
}

/// 記録した束縛 1 件。バッファは識別子と払い出しの世代で指し、Objective-C の型を持たない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct RecordedBinding {
    slot: u32,
    buffer_id: u64,
    generation: u64,
    offset: u64,
}

/// dispatch の実行を許すか。`check_dispatch_args` は引数の数値と宣言の配置だけを見て、カーネルが実際に触る範囲は
/// 保証しない。その保証（シェーダーの検証または実行時の範囲の制限）が入るまで、製品のビルドでは false にして
/// 記録を含む投入を `Unsupported` で拒む。この crate の単体試験のビルドだけが、積み込みの形を確かめるために true にする。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const DISPATCH_EXECUTION_ENABLED: bool = cfg!(test);

/// 記録した dispatch 1 件。`dispatch_ex` が検査の後に積み、投入の時に取り出して compute encoder に積む。
///
/// 定数の bytes は写しを持つ。Objective-C の型を持たないので、記録先の表は `Send + Sync` のままになる。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct DispatchRecord {
    pipeline: u64,
    bindings: Vec<RecordedBinding>,
    constants: Vec<(u32, Vec<u8>)>,
    dispatch_dims: [u32; 3],
    threads_per_threadgroup: [u32; 3],
    threadgroup_memory: Vec<(u32, u32)>,
}

/// 記録したバッファ 1 本。識別子と払い出しの世代で指し、Objective-C の型を持たない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RecordedBuffer {
    buffer_id: u64,
    generation: u64,
}

/// 記録したバッファのコピー・クリア 1 件。`copy_buffer_to_buffer`・`clear_buffer` が検査の後に積む。
///
/// 長さ 0 は積まないので、`size` は 1 以上。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum TransferRecord {
    Copy {
        src: RecordedBuffer,
        src_offset: u64,
        dst: RecordedBuffer,
        dst_offset: u64,
        size: u64,
    },
    Clear {
        buffer: RecordedBuffer,
        offset: u64,
        size: u64,
    },
}

impl TransferRecord {
    /// この記録が触るバッファを、投入の時の確かめと、使っている投入の組への登録のために並べて返す。
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn buffers(&self) -> Vec<RecordedBuffer> {
        match self {
            TransferRecord::Copy { src, dst, .. } => vec![*src, *dst],
            TransferRecord::Clear { buffer, .. } => vec![*buffer],
        }
    }
}

/// 記録先の列の 1 件。dispatch とコピー・クリアを、記録の順のまま 1 つの列に持つ。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum EncoderRecord {
    Dispatch(DispatchRecord),
    Transfer(TransferRecord),
}

impl From<DispatchRecord> for EncoderRecord {
    fn from(record: DispatchRecord) -> Self {
        EncoderRecord::Dispatch(record)
    }
}

impl From<TransferRecord> for EncoderRecord {
    fn from(record: TransferRecord) -> Self {
        EncoderRecord::Transfer(record)
    }
}

#[cfg(test)]
impl PartialEq<DispatchRecord> for EncoderRecord {
    fn eq(&self, other: &DispatchRecord) -> bool {
        matches!(self, EncoderRecord::Dispatch(d) if d == other)
    }
}

/// 続く同じ種類の記録を 1 つにまとめた並び。投入の時に、compute encoder と blit encoder へ積み分ける単位。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum RecordSegment {
    Compute(Vec<DispatchRecord>),
    Transfer(Vec<TransferRecord>),
}

/// 記録先 1 つ分の列を、記録の順のまま、続く同じ種類ごとの並びに分ける。空の列は空を返す。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn split_record_segments(records: Vec<EncoderRecord>) -> Vec<RecordSegment> {
    let mut segments: Vec<RecordSegment> = Vec::new();
    for record in records {
        match (record, segments.last_mut()) {
            (EncoderRecord::Dispatch(d), Some(RecordSegment::Compute(run))) => run.push(d),
            (EncoderRecord::Transfer(t), Some(RecordSegment::Transfer(run))) => run.push(t),
            (EncoderRecord::Dispatch(d), _) => segments.push(RecordSegment::Compute(vec![d])),
            (EncoderRecord::Transfer(t), _) => segments.push(RecordSegment::Transfer(vec![t])),
        }
    }
    segments
}

/// 投入する記録が触るバッファの識別子を、並びの順に 1 回ずつ返す。dispatch の束縛、コピーの元と先、クリアの対象。
///
/// `commit_records` が、使っている投入の組に通し番号を足す相手を決めるのに使う。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn touched_buffer_ids(groups: &[Vec<RecordSegment>]) -> Vec<u64> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    let mut touch = |id: u64| {
        if seen.insert(id) {
            ids.push(id);
        }
    };
    for segment in groups.iter().flatten() {
        match segment {
            RecordSegment::Compute(dispatches) => dispatches
                .iter()
                .flat_map(|record| &record.bindings)
                .for_each(|binding| touch(binding.buffer_id)),
            RecordSegment::Transfer(transfers) => transfers
                .iter()
                .flat_map(TransferRecord::buffers)
                .for_each(|buffer| touch(buffer.buffer_id)),
        }
    }
    ids
}

/// コピー・クリアの記録の時点で、表から引いたバッファ 1 本の事実。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy)]
struct TransferEntry {
    buffer_id: u64,
    /// ハンドルの世代。
    generation: u64,
    /// ハンドルの世代が今の世代と同じか。
    generation_matches: bool,
    /// ハンドルの `size()` が表のバッファの長さと同じか。
    size_matches: bool,
    /// 確保のときに記録した用途。
    usage: BufferUsage,
    /// 表のバッファの長さ。
    allocation_len: u64,
}

/// コピー・クリアの記録の時点で、ハンドル 1 本について引いた事実。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy)]
struct TransferOperand {
    /// ハンドルの払い出し元がこの device か。
    same_device: bool,
    /// 表に項目があれば、その事実。
    entry: Option<TransferEntry>,
}

/// ハンドル 1 本の device・表・世代・大きさを、この順に照らして表の事実を返す。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_transfer_operand(operand: TransferOperand) -> Result<TransferEntry, ContractError> {
    if !operand.same_device {
        return Err(ContractError::DeviceMismatch);
    }
    let Some(entry) = operand.entry else {
        return Err(ContractError::InvalidArgument(
            "buffer handle is not in this device's table".into(),
        ));
    };
    if !entry.generation_matches {
        return Err(ContractError::InvalidArgument(
            "buffer handle generation does not match this device".into(),
        ));
    }
    if !entry.size_matches {
        return Err(ContractError::InvalidArgument(
            "buffer handle size does not match the buffer length".into(),
        ));
    }
    Ok(entry)
}

/// コピーの元・先とクリアの対象の offset と長さの整列を照らす。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_transfer_alignment(op: &str, offsets: &[u64], size: u64) -> Result<(), ContractError> {
    if offsets
        .iter()
        .chain(std::iter::once(&size))
        .any(|value| value % BUFFER_OFFSET_ALIGN != 0)
    {
        return Err(ContractError::InvalidArgument(format!(
            "{op}: offset and size must be multiples of {BUFFER_OFFSET_ALIGN}"
        )));
    }
    Ok(())
}

/// `copy_buffer_to_buffer` の記録の時点の照らし。device に触らない。
///
/// 照らす順は、device（`src` → `dst`）・表と世代と大きさ（`src` → `dst`）・用途（`src` → `dst`）・範囲（`src` → `dst`）・
/// 整列・同じバッファの拒否・長さ 0。各行は全部のバッファに当ててから次の行へ進む。通って長さが 0 なら
/// `Ok(None)`（何も記録しない）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_copy_record(
    src: TransferOperand,
    src_offset: u64,
    dst: TransferOperand,
    dst_offset: u64,
    size: u64,
) -> Result<Option<TransferRecord>, ContractError> {
    if !src.same_device || !dst.same_device {
        return Err(ContractError::DeviceMismatch);
    }
    let src_entry = check_transfer_operand(src)?;
    let dst_entry = check_transfer_operand(dst)?;
    for (entry, role) in [
        (src_entry, UsageRole::CopyBufferSource),
        (dst_entry, UsageRole::CopyBufferDestination),
    ] {
        match validate_usage_for_role(entry.usage, role) {
            Ok(()) => {}
            Err(ContractError::InvalidArgument(msg)) => {
                return Err(ContractError::InvalidArgument(format!(
                    "copy_buffer_to_buffer: {msg}"
                )));
            }
            Err(other) => return Err(other),
        }
    }
    validate_buffer_range(src_offset, size, src_entry.allocation_len)?;
    validate_buffer_range(dst_offset, size, dst_entry.allocation_len)?;
    check_transfer_alignment("copy_buffer_to_buffer", &[src_offset, dst_offset], size)?;
    if src_entry.buffer_id == dst_entry.buffer_id {
        return Err(ContractError::InvalidArgument(
            "copy_buffer_to_buffer: source and destination must be different buffers".into(),
        ));
    }
    if size == 0 {
        return Ok(None);
    }
    Ok(Some(TransferRecord::Copy {
        src: RecordedBuffer {
            buffer_id: src_entry.buffer_id,
            generation: src_entry.generation,
        },
        src_offset,
        dst: RecordedBuffer {
            buffer_id: dst_entry.buffer_id,
            generation: dst_entry.generation,
        },
        dst_offset,
        size,
    }))
}

/// `clear_buffer` の記録の時点の照らし。device に触らない。
///
/// 照らす順は、device・表と世代と大きさ・用途（`UPLOAD`）・範囲・整列・長さ 0。通って長さが 0 なら `Ok(None)`。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_clear_record(
    buffer: TransferOperand,
    offset: u64,
    size: u64,
) -> Result<Option<TransferRecord>, ContractError> {
    let entry = check_transfer_operand(buffer)?;
    if !entry.usage.contains(BufferUsage::UPLOAD) {
        return Err(ContractError::InvalidArgument(
            "clear_buffer: buffer usage lacks UPLOAD".into(),
        ));
    }
    validate_buffer_range(offset, size, entry.allocation_len)?;
    check_transfer_alignment("clear_buffer", &[offset], size)?;
    if size == 0 {
        return Ok(None);
    }
    Ok(Some(TransferRecord::Clear {
        buffer: RecordedBuffer {
            buffer_id: entry.buffer_id,
            generation: entry.generation,
        },
        offset,
        size,
    }))
}

/// 投入の時のコピー・クリアのバッファの確かめ。全記録の全バッファを並びの順に見て、最初に外れたものを
/// `InvalidArgument` で返す。規則は `check_recorded_buffers` と同じ（表に有る・表の世代が記録の世代と同じ・
/// 記録の世代が今の世代と同じ）。副作用は持たない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_recorded_transfers(
    records: &[TransferRecord],
    lookup: impl Fn(u64) -> Option<u64>,
    current_generation: u64,
) -> Result<(), ContractError> {
    for buffer in records.iter().flat_map(TransferRecord::buffers) {
        let alive = buffer.generation == current_generation
            && lookup(buffer.buffer_id) == Some(buffer.generation);
        if !alive {
            return Err(ContractError::InvalidArgument(
                "a copied or cleared buffer was freed before submit".into(),
            ));
        }
    }
    Ok(())
}
/// 投入の時の束縛のバッファの確かめ。全記録の全束縛を並びの順に見て、最初に外れたものを `InvalidArgument` で返す。
///
/// 外れるのは、識別子が表に無い（`lookup` が `None`）・表の項目の世代が記録の世代と違う・記録の世代が
/// 今の世代と違うとき（COMP-39）。メッセージに束縛の slot の番号を載せる。副作用は持たない。
/// `submit`・`submit_many` が積む前に呼び、1 件でも外れれば何も積まない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_recorded_buffers(
    records: &[Vec<DispatchRecord>],
    lookup: impl Fn(u64) -> Option<u64>,
    current_generation: u64,
) -> Result<(), ContractError> {
    for binding in records.iter().flatten().flat_map(|r| r.bindings.iter()) {
        let alive = binding.generation == current_generation
            && lookup(binding.buffer_id) == Some(binding.generation);
        if !alive {
            return Err(ContractError::InvalidArgument(format!(
                "a bound buffer was freed before submit (binding slot {})",
                binding.slot
            )));
        }
    }
    Ok(())
}

/// 記録先ごとの記録の列を、compute encoder 1 つ分の並び（run）に分ける純粋な計画。
///
/// 各要素は（記録, `setComputePipelineState` を呼ぶか）。空の記録先は run を作らず、記録先どうしは run を共有しない。
/// run の中で直前の記録とパイプラインが同じなら呼ばない。それまでの記録が設定した共有メモリの index の
/// どれかを次の記録が持たないときは、その記録の前で run を切り、新しい run の先頭として呼ぶ。
/// 記録を run に移して返すので、実行する側は run ごとに開く・各記録を積む・閉じるを順に回すだけでよい。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn encode_plan<T>(
    groups: Vec<Vec<T>>,
    pipeline_of: impl Fn(&T) -> u64,
    threadgroup_indices_of: impl Fn(&T) -> &[u32],
) -> Vec<Vec<(T, bool)>> {
    let mut runs = Vec::new();
    for group in groups {
        let mut run: Vec<(T, bool)> = Vec::new();
        let mut last_pipeline = 0;
        let mut set_indices: HashSet<u32> = HashSet::new();
        for record in group {
            let indices = threadgroup_indices_of(&record);
            let covers = set_indices.iter().all(|i| indices.contains(i));
            let pipeline = pipeline_of(&record);
            let set_pipeline = if run.is_empty() {
                true
            } else if covers {
                pipeline != last_pipeline
            } else {
                runs.push(std::mem::take(&mut run));
                set_indices.clear();
                true
            };
            set_indices.extend(indices.iter().copied());
            last_pipeline = pipeline;
            run.push((record, set_pipeline));
        }
        if !run.is_empty() {
            runs.push(run);
        }
    }
    runs
}

/// function constant の `index` の上限（含む）。MSL 4.1 仕様の 5.8 節（Program Scope Function Constants）が
/// 許す範囲 0〜65535 の上端で、Apple の公開文書に基づく。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAX_FUNCTION_CONSTANT_INDEX: u32 = 65535;

/// function constant の `index` が Metal の許す範囲（0〜`MAX_FUNCTION_CONSTANT_INDEX`）を超えるものがあれば
/// `InvalidArgument`（最初の範囲外の番号を載せる）。Metal の API を呼ぶ前に、重複の検査より先に行う。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_constant_index_range(constants: &[FunctionConstant]) -> Result<(), ContractError> {
    match constants
        .iter()
        .find(|c| c.index > MAX_FUNCTION_CONSTANT_INDEX)
    {
        Some(c) => Err(ContractError::InvalidArgument(format!(
            "function constant index out of range: {} (max {MAX_FUNCTION_CONSTANT_INDEX})",
            c.index
        ))),
        None => Ok(()),
    }
}

/// function constant の `index` に重複があれば `InvalidArgument`（重複した最初の番号を載せる）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_unique_constants(constants: &[FunctionConstant]) -> Result<(), ContractError> {
    let mut seen = HashSet::new();
    for constant in constants {
        if !seen.insert(constant.index) {
            return Err(ContractError::InvalidArgument(format!(
                "duplicate function constant index: {}",
                constant.index
            )));
        }
    }
    Ok(())
}

/// function constant の値の種別。Metal の `MTLDataType` の `UInt`・`Bool` に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
enum ConstantKind {
    /// 32 ビット符号なし整数（`MTLDataType::UInt`。4 バイト）。
    UInt,
    /// 真偽値（`MTLDataType::Bool`。1 バイト）。
    Bool,
}

impl ConstantKind {
    /// この種別の値が Metal に渡るときのバイト数。
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    const fn byte_len(self) -> usize {
        match self {
            Self::UInt => 4,
            Self::Bool => 1,
        }
    }
}

/// function constant の値を（種別, ネイティブエンディアンのバイト列）に写す。
///
/// `FunctionConstantValue` は `#[non_exhaustive]` なので、知らない型は `Unsupported`（fail-closed）。
/// 返すバイト列の長さは種別の `byte_len` と一致する（`Bool` は偽が 0、真が 1）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn constant_wire(value: &FunctionConstantValue) -> Result<(ConstantKind, Vec<u8>), ContractError> {
    match value {
        FunctionConstantValue::U32(v) => Ok((ConstantKind::UInt, v.to_ne_bytes().to_vec())),
        FunctionConstantValue::Bool(v) => Ok((ConstantKind::Bool, vec![u8::from(*v)])),
        _ => Err(ContractError::Unsupported {
            op: "create_pipeline",
            backend: BackendKind::Metal,
        }),
    }
}

/// function constant の並びを、重複の検査と値の写しを済ませた（番号, 種別, バイト列）の並びにする。
/// Metal の API を呼ぶ前に、`create_pipeline` から呼ばれる。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn prepare_constants(
    constants: &[FunctionConstant],
) -> Result<Vec<(u32, ConstantKind, Vec<u8>)>, ContractError> {
    check_constant_index_range(constants)?;
    check_unique_constants(constants)?;
    constants
        .iter()
        .map(|c| constant_wire(&c.value).map(|(kind, bytes)| (c.index, kind, bytes)))
        .collect()
}

/// 能力の要求つきの compute のパイプラインの生成の受け付け（TASK-176 のポインタ）。
///
/// 宣言のまとめ、入力の分類、コンパイルの計画、`layout.slots` と function constant の検査、能力の照らしの順に行う。
/// device にも Metal の API にも触らない。`MetalDevice::create_pipeline_with_requirements` が、
/// Metal の API を呼ぶ前に呼ぶ。通れば受け付けた入力と、宣言をまとめた要求の列を返す。
/// 能力が足りないときは、最初の 1 件の `CapabilityInsufficient` を返す。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn accept_compute_request<'a, C: Capabilities + ?Sized>(
    caps: &C,
    input: &PipelineInput<'a>,
    layout: &BindingLayout,
    requirements: &[Requirement],
) -> Result<(AcceptedPipelineInput<'a>, Vec<Requirement>), ContractError> {
    let merged = merge_requirements(&[], requirements)?;
    let accepted = classify_pipeline_input(input)?;
    compile_plan(input)?;
    check_unique_slots(&layout.slots)?;
    prepare_constants(accepted.2)?;
    check_requirements(caps, &merged)?;
    Ok((accepted, merged))
}

/// 関数が宣言する function constant の（番号, 必須か）の並びと、渡した番号から、足りない必須の番号を
/// 小さい順に重複なしで返す。Metal に触らない純粋な関数で、`create_pipeline` が特殊化の前に呼ぶ。
///
/// 必須でない宣言は渡されなくてよい。宣言に無い番号を渡しても咎めない（Metal はそれを無視する）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn missing_required_constants(declared: &[(usize, bool)], provided: &[u32]) -> Vec<usize> {
    let mut missing: Vec<usize> = declared
        .iter()
        .filter(|(index, required)| {
            *required
                && !provided
                    .iter()
                    .any(|p| usize::try_from(*p).is_ok_and(|p| p == *index))
        })
        .map(|(index, _)| *index)
        .collect();
    missing.sort_unstable();
    missing.dedup();
    missing
}

/// 足りない必須の番号（空でない）から、`ArtifactRejected { kind: "msl" }` の理由の文を作る。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn missing_required_reason(missing: &[usize]) -> String {
    let list = missing
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    format!("required function constant at index {list} was not provided")
}

/// 世代の源が尽きて、ロストの世代を取り直せなかったことを表す。状態は変わっていない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct GenerationExhausted;

/// ロストの状態。最初のロストの理由と、登録されたコールバック 1 つを錠の中に持つ。
///
/// device に触らない純粋な型で、Metal の device の型 `MetalDevice` が 1 つ持つ（TASK-2932、DEV-80、TASK-271）。
/// 模擬のロストと実際のロストの検出（TASK-192）が同じ状態を使うので、どのビルドにもある。
/// 世代の格納先と取り直しの源は呼び出し側が渡すので、device が無い環境でも単体で確かめられる。
/// `Drop` ではコールバックを呼ばない。
#[derive(Default)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct LostState {
    inner: Mutex<LostInner>,
}

#[derive(Default)]
struct LostInner {
    /// 最初のロストの理由。`Some` になったら 2 回目以降のロストは無視する。
    reason: Option<DeviceLostReason>,
    /// 登録されたコールバック。ロストで `take` されるので、ロストの後に登録したものは呼ばれない。
    callback: Option<LostCallback>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl LostState {
    /// 毒化していても中身を取り出す。panic しない。
    fn lock(&self) -> MutexGuard<'_, LostInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// コールバックを登録する。登録済みなら上書きし、ロスト済みなら保持するだけで呼ばない。
    ///
    /// 呼ぶのは feature `fault-injection` の下の `DeviceLostNotify` だけ。
    #[cfg(feature = "fault-injection")]
    fn set_callback(&self, callback: LostCallback) {
        // 上書きされた古いコールバックの `Drop` が再入しても詰まらないよう、錠を放してから捨てる。
        let old = self.lock().callback.replace(callback);
        drop(old);
    }

    /// ロストが起きたか（模擬か検出かを問わない）。device の操作の照らしと単体の試験が読む。
    fn is_lost(&self) -> bool {
        self.lock().reason.is_some()
    }

    /// 1 回目だけ、理由の記録・世代の取り直し・コールバックの取り出しを錠の中で行い、錠を放してから
    /// 指定の理由でコールバックを 1 回呼ぶ。1 回目なら `Ok(true)`、2 回目以降は何もせず `Ok(false)`。
    ///
    /// 世代は原子の値として読まれる。理由とコールバックは錠の中だけで読む。
    ///
    /// 世代は `source` から 1 つ取って `generation` へ書く。`source` が尽きていたら、理由も世代も
    /// コールバックも変えずに `Err` を返す。コールバックの中から同じ状態を呼んでも詰まらない。
    fn lose(
        &self,
        reason: DeviceLostReason,
        generation: &AtomicU64,
        source: &AtomicU64,
    ) -> Result<bool, GenerationExhausted> {
        let callback = {
            let mut inner = self.lock();
            if inner.reason.is_some() {
                return Ok(false);
            }
            let next = take_next(source).ok_or(GenerationExhausted)?;
            generation.store(next, Ordering::Release);
            inner.reason = Some(reason.clone());
            inner.callback.take()
        };
        if let Some(callback) = callback {
            callback(reason);
        }
        Ok(true)
    }
}

/// 門の待ちの上限。積んでからこの時間が過ぎると、門が閉じたままでも門を開け、投入が先へ進む。
#[cfg(feature = "fault-injection")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const GATE_EXPIRY: std::time::Duration = std::time::Duration::from_millis(500);

/// 門の待ちの値が尽きて、次の門を積めないことを表す。状態は変わっていない。
#[cfg(feature = "fault-injection")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct GateValueExhausted;

/// 試験用の門の値の状態（TASK-319）。仕込みの有無・積んだ門の最大の値・開けた値を持つ。
///
/// 門は共有の event の値で表す。値 `n` の門は event の値が `n` 以上になると開く。開けた値は下げない。
/// device に触らない純粋な型で、`MetalDevice` が錠の中に 1 つ持つ。event への書き込みは呼び出し側が、
/// 返された値で行う。
#[cfg(feature = "fault-injection")]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct GateValues {
    /// 門が仕込まれているか。次に確定する投入が積んで外す。
    armed: bool,
    /// 積んだ門の最大の値。0 は 1 つも積んでいない。
    issued: u64,
    /// event に書いた最大の値。
    opened: u64,
}

#[cfg(feature = "fault-injection")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl GateValues {
    /// 門を仕込む。仕込み済みなら何もしない。
    fn arm(&mut self) {
        self.armed = true;
    }

    /// 仕込みがあれば、次に積む門の値を返す。仕込みは外さない（確定の後に `issue` で外す）。
    /// 仕込みが無ければ `Ok(None)`。値が尽きていたら `Err`。
    fn next_wait(&self) -> Result<Option<u64>, GateValueExhausted> {
        if !self.armed {
            return Ok(None);
        }
        self.issued
            .checked_add(1)
            .map(Some)
            .ok_or(GateValueExhausted)
    }

    /// 値 `value` の門を積んだとして、仕込みを外す。
    fn issue(&mut self, value: u64) {
        self.armed = false;
        self.issued = value;
    }

    /// 仕込みを外し、積んだ門を全部開ける値を返す。開ける門が無ければ `None`。
    fn open_all(&mut self) -> Option<u64> {
        self.armed = false;
        self.raise(self.issued)
    }

    /// 上限の過ぎた値 `value` の門を開ける値を返す。もう開いていれば `None`。
    fn expire(&mut self, value: u64) -> Option<u64> {
        self.raise(value)
    }

    /// 開けた値を `value` まで上げる。上がったときだけ `Some(value)`。下げない。
    fn raise(&mut self, value: u64) -> Option<u64> {
        if value > self.opened {
            self.opened = value;
            Some(value)
        } else {
            None
        }
    }
}

/// 駆動してから、照合と払い出しに使う世代を読み直して返す。
///
/// 駆動は利用者の callback を同期で呼ぶので、その中から `simulate_device_lost` へ再入すると世代が変わり得る。
/// 駆動の前に読んだ値で照合や払い出しをすると、成功して返したハンドルや印が直後の操作で世代不一致になる。
/// そこで、駆動には駆動の前に読んだ世代 `g0` を渡し、照合と払い出しには駆動の後の値を使う
/// （1 つの操作で世代を読むのは、駆動に 1 回、照合と払い出しに 1 回）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn driven_generation(drive: impl FnOnce(u64), read: impl Fn() -> u64) -> u64 {
    drive(read());
    read()
}

/// 表から、識別子が `id` で払い出しの世代が `generation` の項目だけを外して返す。
///
/// 識別子は払い出しのたびに新しいので、一致する項目はそのハンドルを払い出したときの項目だけ。
/// 世代が違う・表に無い識別子は何も外さない。`free` が使う（ロストの後でも、ロスト前のハンドルで外せる）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn remove_issued<T>(
    map: &mut HashMap<u64, T>,
    id: u64,
    generation: u64,
    issued_generation: impl Fn(&T) -> u64,
) -> Option<T> {
    match map.get(&id) {
        Some(entry) if issued_generation(entry) == generation => map.remove(&id),
        _ => None,
    }
}

/// コマンドバッファ 1 つの状態。`MTLCommandBufferStatus` を写す。試験では偽の値を使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
enum BufState {
    /// 完了した。
    Done,
    /// `Error` で終わった。
    Failed,
    /// 未完了。
    Running,
}

/// 1 回の投入（コマンドバッファの列）の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
enum GroupState {
    Pending,
    Completed,
    Failed,
}

/// 列のどれかが `Failed` なら失敗、全部が `Done` なら完了、他は未完了とする。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn group_state_of(states: impl IntoIterator<Item = BufState>) -> GroupState {
    let mut all_done = true;
    for state in states {
        match state {
            BufState::Failed => return GroupState::Failed,
            BufState::Running => all_done = false,
            BufState::Done => {}
        }
    }
    if all_done {
        GroupState::Completed
    } else {
        GroupState::Pending
    }
}

/// 実際のデバイスロストとして扱うエラーの値（TASK-192 のポインタ）。
///
/// `imp` の外に置くので数で持つ。Metal の定数との対応は macOS の単体試験 `loss_code_constant_tests` が照らす。
const DEVICE_LOSS_CODES: [isize; 4] = [2, 4, 7, 11];

/// エラーの値が実際のデバイスロストを示す値か。値だけで判定する。device に触らない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn is_device_loss_code(code: isize) -> bool {
    DEVICE_LOSS_CODES.contains(&code)
}

/// コマンドバッファ 1 つの状態と、ロストの印を立てるかを決める。device に触らない。
///
/// `failed` は `Error` で終わったこと、`completed` は完了したこと。`error_code` は `failed` のときだけ 1 回呼び、
/// その値が `is_device_loss_code` に当たれば印を立てる（`Some` でも当たらない値と `None` は立てない）。
/// 列の状態は今までどおり `Failed`・`Done`・`Running` で、印は別に返す（`GroupState` は増やさない）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn observe_buffer(
    failed: bool,
    completed: bool,
    error_code: impl FnOnce() -> Option<isize>,
) -> (BufState, bool) {
    if failed {
        (
            BufState::Failed,
            error_code().is_some_and(is_device_loss_code),
        )
    } else if completed {
        (BufState::Done, false)
    } else {
        (BufState::Running, false)
    }
}

/// 時刻の表が持つ件数の上限。超えたら通し番号の小さいものから捨てる。
#[cfg(any(test, feature = "native-blocking-wait"))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const TIMING_TABLE_MAX: usize = 1024;

/// コマンドバッファの列の (開始, 終了)（秒）から、投入全体の (最小の開始, 最大の終了) を求める。
///
/// 空の列・有限でない値・0 以下の値（Metal は時刻を得られないとき 0 を返す）・終了が開始より前の組があれば
/// `None`（時刻として残さない）。
#[cfg(any(test, feature = "native-blocking-wait"))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn span_of(times: impl IntoIterator<Item = (f64, f64)>) -> Option<(f64, f64)> {
    let mut span: Option<(f64, f64)> = None;
    for (start, end) in times {
        if !start.is_finite() || !end.is_finite() || start <= 0.0 || end <= 0.0 || end < start {
            return None;
        }
        span = Some(match span {
            None => (start, end),
            Some((s, e)) => (s.min(start), e.max(end)),
        });
    }
    span
}

/// `on_complete` に渡された callback。native 版の `CommandQueue::on_complete` の引数と同じ型。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
type Callback = Box<dyn FnOnce(CompletionState) + Send>;

/// 投入済みの表と、`on_complete` の登録の表。投入の通し番号は device ごとに 1 から払い出す。
///
/// `G` は 1 回の投入が持つ列の型で、本物では Objective-C のコマンドバッファの列、試験では偽の状態の列。
/// `C` は登録された callback の型。
///
/// 登録の表と投入済みの表は同じ錠の中に置く。device のほかの錠（`buffers`・`pipelines`・`open`）とは、
/// バッファ -> パイプライン -> 記録先 -> 投入済みの順にだけ入れ子で取る（逆の向きでは取らない）。callback はどの錠も握らずに呼ぶ。
/// 登録の判定は `state_of` が行い、`pending` から回収で外れた番号でも watermark と失敗の集合から
/// 終端の値が決まるので、登録の表は `pending` と独立に持てる。
/// callback は必ず表から外して錠を放してから呼ぶ。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct Submissions<G, C = Callback> {
    /// 次に払い出す通し番号。
    next_sequence: u64,
    /// この番号以下は回収済み（失敗の集合にあるものを除き完了）。
    watermark: u64,
    /// 通し番号から列への表。回収されるまで保持する。
    pending: BTreeMap<u64, G>,
    /// 失敗として回収した通し番号。watermark 以下の失敗の番号だけを持つので、増えるのは失敗の件数だけ。
    failed: HashSet<u64>,
    /// 通し番号から (開始, 終了)（秒）への表。書くのは完了で起きる待ち（`wait_blocking(None)`）が完了を検出した時だけ。
    /// `TIMING_TABLE_MAX` 件を超えたら通し番号の最も小さいものから捨てる。
    timings: BTreeMap<u64, (f64, f64)>,
    /// 未完了のまま登録された callback。(通し番号, 登録したときの印の世代, callback) を登録の順に持つ。
    /// 呼ぶときに表から外すので、どれも 1 回しか呼ばれない。
    /// 世代が device の今の世代と違う項目は、Metal の完了状態に関わらず `Lost` で呼ぶ（`poll` と同じ値）。
    callbacks: Vec<(u64, u64, C)>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl<G, C> Submissions<G, C> {
    /// 何も投入していない表。
    fn new() -> Self {
        Self {
            next_sequence: 1,
            watermark: 0,
            pending: BTreeMap::new(),
            failed: HashSet::new(),
            timings: BTreeMap::new(),
            callbacks: Vec::new(),
        }
    }

    /// 時刻を表に書く。上限を超えた分は通し番号の最も小さいものから捨てる。
    #[cfg(any(test, feature = "native-blocking-wait"))]
    fn record_timing(&mut self, sequence: u64, start_seconds: f64, end_seconds: f64) {
        self.timings.insert(sequence, (start_seconds, end_seconds));
        while self.timings.len() > TIMING_TABLE_MAX {
            self.timings.pop_first();
        }
    }

    /// `sequence` がこの表の `submit` の返していない番号（0 と、次に払い出す番号以上）なら、最後に返した番号を返す。
    /// 返した番号なら `None`。表は変えない。
    #[cfg(any(test, feature = "native-blocking-wait"))]
    fn unissued_last(&self, sequence: u64) -> Option<u64> {
        (sequence == 0 || sequence >= self.next_sequence).then(|| self.next_sequence - 1)
    }

    /// 完了を待ち終えた時の時刻の扱い。`record` が真で `span` が `Some` の時だけ表へ書き、書いたかを返す。
    ///
    /// `wait_blocking(None)` だけが `record = true` で呼ぶ。期限付きの待ちと `on_complete` は呼ばない。
    /// `span` は完了を確かめた列の `span_of` の値で、未完了・不正な時刻なら `None`。
    #[cfg(any(test, feature = "native-blocking-wait"))]
    fn complete_wait(&mut self, sequence: u64, span: Option<(f64, f64)>, record: bool) -> bool {
        match (record, span) {
            (true, Some((start, end))) => {
                self.record_timing(sequence, start, end);
                true
            }
            _ => false,
        }
    }

    /// 通し番号の GPU 側の時刻の問合せ。表と投入済みの表を見るだけで、回収も状態の変更もしない。
    ///
    /// 時刻の表にあれば `Available`。無ければ、投入済みの表にあるものは未完了が `Pending`、
    /// 時刻を残さずに完了したものが `Reclaimed`、失敗が `Unavailable`。表から外れた番号は、失敗の集合にあれば
    /// `Unavailable`、watermark 以下の他は（時刻を残さずに完了した・表から捨てられたものとして）`Reclaimed`。
    /// 0 と払い出していない番号は `Unavailable`。
    fn timing_of(&self, sequence: u64, classify: impl Fn(&G) -> GroupState) -> GpuTiming {
        if let Some(&(start_seconds, end_seconds)) = self.timings.get(&sequence) {
            return GpuTiming::Available {
                start_seconds,
                end_seconds,
            };
        }
        if let Some(group) = self.pending.get(&sequence) {
            return match classify(group) {
                GroupState::Pending => GpuTiming::Pending,
                GroupState::Completed => GpuTiming::Reclaimed,
                GroupState::Failed => GpuTiming::Unavailable,
            };
        }
        if self.failed.contains(&sequence) {
            return GpuTiming::Unavailable;
        }
        if sequence >= 1 && sequence <= self.watermark {
            GpuTiming::Reclaimed
        } else {
            GpuTiming::Unavailable
        }
    }

    /// callback を登録する。回収はしない（登録は駆動の呼び出しではない）。
    ///
    /// 番号の状態が終端なら登録せず、callback と状態を返す。呼ぶのは錠を放してから。
    /// `Pending` なら表に積んで `None`。
    fn register(
        &mut self,
        sequence: u64,
        generation: u64,
        current_generation: u64,
        callback: C,
        classify: impl Fn(&G) -> GroupState,
    ) -> Option<(C, CompletionState)> {
        // 登録の世代が今より小さければ、ロストの掃き出しがすでに済んでいる。積まずにその場で `Lost` を返す。
        if generation < current_generation {
            return Some((callback, CompletionState::Lost));
        }
        match self.state_of(sequence, classify) {
            CompletionState::Pending => {
                self.callbacks.push((sequence, generation, callback));
                None
            }
            done => Some((callback, done)),
        }
    }

    /// 回収してから、終端になった登録を表から外して返す。`Pending` のものは残す。
    ///
    /// 先頭が未完了で回収が止まっていても、後ろの完了済みの列の登録は外れる。呼ぶのは錠を放してから。
    /// 登録の件数に比例して走査する。判定（`classify`）をすべて済ませてから外すので、判定が panic しても登録は失われない。
    fn take_terminal(
        &mut self,
        current_generation: u64,
        classify: impl Fn(&G) -> GroupState + Copy,
    ) -> Vec<(C, u64, CompletionState)> {
        // 回収が止まった先頭は再分類せず `Pending` に残す（間に完了が挟まっても、表に残したまま配らない）。
        let stalled = self.reclaim_observing(classify);
        let states: Vec<CompletionState> = self
            .callbacks
            .iter()
            .map(|(sequence, generation, _)| {
                if stalled == Some(*sequence) && *generation == current_generation {
                    return CompletionState::Pending;
                }
                self.delivery_state(*sequence, *generation, current_generation, classify)
            })
            .collect();
        let mut ready = Vec::new();
        let mut kept = Vec::new();
        for ((sequence, generation, callback), state) in
            std::mem::take(&mut self.callbacks).into_iter().zip(states)
        {
            match state {
                CompletionState::Pending => kept.push((sequence, generation, callback)),
                done => ready.push((callback, generation, done)),
            }
        }
        self.callbacks = kept;
        ready
    }

    /// 登録の配る値。世代の源は単調に増えるので、古い扱いは登録の世代が比べる世代より小さいときだけ。
    ///
    /// - 登録の世代 < 比べる世代: 列の状態に関わらず `Lost`（その token の `poll` と同じ値）
    /// - 登録の世代 > 比べる世代: 読んだ世代のほうが古い。触れずに `Pending`（次の駆動に残す）
    /// - 等しい: 列の状態
    fn delivery_state(
        &self,
        sequence: u64,
        generation: u64,
        current_generation: u64,
        classify: impl Fn(&G) -> GroupState,
    ) -> CompletionState {
        if generation < current_generation {
            return CompletionState::Lost;
        }
        if generation > current_generation {
            return CompletionState::Pending;
        }
        self.state_of(sequence, classify)
    }

    /// 世代が今より小さい登録を全部外し、`Lost` を付けて返す。同じ世代と新しい世代の登録は残す。呼ぶのは錠を放してから。
    ///
    /// ロストの後に、まだ呼ばれていない完了の callback を `poll` と同じ値で呼ぶために使う。
    fn take_stale(&mut self, current_generation: u64) -> Vec<(C, u64, CompletionState)> {
        let mut stale = Vec::new();
        let mut kept = Vec::new();
        for (sequence, generation, callback) in std::mem::take(&mut self.callbacks) {
            if generation < current_generation {
                stale.push((callback, generation, CompletionState::Lost));
            } else {
                kept.push((sequence, generation, callback));
            }
        }
        self.callbacks = kept;
        stale
    }

    /// 登録されている番号の列の完了を `wait` で待つ。`Drop` が残りを呼び切る前に使う。
    fn wait_registered(&self, wait: impl Fn(&G)) {
        for (sequence, _, _) in &self.callbacks {
            if let Some(group) = self.pending.get(sequence) {
                wait(group);
            }
        }
    }

    /// 投入済みの列を、登録の有無に関わらず全部 `wait` で待つ。`Drop` が使う。
    fn wait_pending(&self, wait: impl Fn(&G)) {
        for group in self.pending.values() {
            wait(group);
        }
    }

    /// 登録を全部外して、状態をすべて `Lost` にして返す（世代はそのまま）。明示の破棄が使う。
    fn take_all_lost(&mut self) -> Vec<(C, u64, CompletionState)> {
        std::mem::take(&mut self.callbacks)
            .into_iter()
            .map(|(_, generation, callback)| (callback, generation, CompletionState::Lost))
            .collect()
    }

    /// 登録を全部外して返す。待ったあとでも `Pending` の番号は `Lost`（起きないはずの経路の fail-closed）。
    ///
    /// 判定を済ませてから外すので、判定が panic しても登録は失われない。
    fn take_all(
        &mut self,
        current_generation: u64,
        classify: impl Fn(&G) -> GroupState + Copy,
    ) -> Vec<(C, u64, CompletionState)> {
        self.reclaim(classify);
        let states: Vec<CompletionState> = self
            .callbacks
            .iter()
            .map(|(sequence, generation, _)| {
                // 最後の掃き出しなので、新しい世代の登録も今の世代として通常の判定にする。
                let compared = (*generation).max(current_generation);
                terminal_state(self.delivery_state(*sequence, *generation, compared, classify))
            })
            .collect();
        std::mem::take(&mut self.callbacks)
            .into_iter()
            .zip(states)
            .map(|((_, generation, callback), state)| (callback, generation, state))
            .collect()
    }

    /// 通し番号の昇順に、決着した先頭から表を外して watermark を進める。未完了で止まる。
    ///
    /// 先頭が未完了なら、後ろが完了していても回収しない。失敗は失敗の集合に移す（完了として数えない）。
    fn reclaim(&mut self, classify: impl Fn(&G) -> GroupState) {
        let _ = self.reclaim_observing(classify);
    }

    /// `reclaim` と同じ。回収が止まった先頭の通し番号（そのとき `Pending` と分類した列）を返す。
    ///
    /// 呼び出しの中で返す状態は、この分類から決める。Metal のコマンドバッファの状態は呼ぶたびに読み直すので、
    /// 回収のあとに同じ列を分類し直すと、間に完了が挟まって「`Complete` を返したのに表に残る」ことが起きる。
    /// 返した番号の列は `Pending` として答えれば、非 `Pending` を返した番号（先頭まで決着済み）は必ず表から外れている。
    /// 先頭より後ろの列は回収しない設計のままで、後ろの列の状態は答える側で分類する。
    fn reclaim_observing(&mut self, classify: impl Fn(&G) -> GroupState) -> Option<u64> {
        while let Some(entry) = self.pending.first_entry() {
            let sequence = *entry.key();
            match classify(entry.get()) {
                GroupState::Pending => return Some(sequence),
                GroupState::Completed => {
                    entry.remove();
                }
                GroupState::Failed => {
                    entry.remove();
                    self.failed.insert(sequence);
                }
            }
            self.watermark = sequence;
        }
        None
    }

    /// 回収してから通し番号の完了状態を答える（`poll` の錠の中の本体）。
    ///
    /// 回収が `Pending` で止まった先頭の番号は、再分類せずに `Pending` と答える。
    fn reclaim_and_state_of(
        &mut self,
        sequence: u64,
        classify: impl Fn(&G) -> GroupState,
    ) -> CompletionState {
        if self.reclaim_observing(&classify) == Some(sequence) {
            return CompletionState::Pending;
        }
        self.state_of(sequence, classify)
    }

    /// 回収してから通し番号の拡張した完了状態を答える（`poll_ex` の錠の中の本体）。`reclaim_and_state_of` と同じ規則。
    fn reclaim_and_state_ex_of(
        &mut self,
        sequence: u64,
        classify: impl Fn(&G) -> GroupState,
    ) -> CompletionStateEx {
        if self.reclaim_observing(&classify) == Some(sequence) {
            return CompletionStateEx::Pending;
        }
        self.state_ex_of(sequence, classify)
    }

    /// 通し番号 1 つの投入が終わっているか（完了か失敗。走っているあいだは偽）。前後の番号の状態は見ない。
    ///
    /// 読み取りだけで、回収も世代の照合もしない。表にあれば列の状態、無ければ watermark 以下（回収済みの完了と失敗）が真。
    /// 表に無く watermark を超える番号と 0 は、状態が分からないので偽（終わっていないとして扱う）。
    /// バッファの使用中の判定は、この関数を `InFlightUses::in_use` に渡して行う。
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn is_finished(&self, sequence: u64, classify: impl Fn(&G) -> GroupState) -> bool {
        match self.pending.get(&sequence) {
            Some(group) => classify(group) != GroupState::Pending,
            None => (1..=self.watermark).contains(&sequence),
        }
    }

    /// 通し番号の完了状態。呼ぶ前に `reclaim` しておく。
    ///
    /// 表にあれば列の状態、無ければ失敗の集合にあるものと未払い出しの番号（0 を含む）は `Lost`、
    /// watermark 以下の他は `Complete`。
    fn state_of(&self, sequence: u64, classify: impl Fn(&G) -> GroupState) -> CompletionState {
        if let Some(group) = self.pending.get(&sequence) {
            return match classify(group) {
                GroupState::Pending => CompletionState::Pending,
                GroupState::Completed => CompletionState::Complete,
                GroupState::Failed => CompletionState::Lost,
            };
        }
        if self.failed.contains(&sequence) {
            return CompletionState::Lost;
        }
        if sequence >= 1 && sequence <= self.watermark {
            CompletionState::Complete
        } else {
            CompletionState::Lost
        }
    }

    /// 通し番号の拡張した完了状態。呼ぶ前に `reclaim` しておく。
    ///
    /// 表にあれば列の状態（失敗は `RuntimeError`）、失敗の集合にあるものは `RuntimeError`、
    /// watermark 以下の他は `Complete`。表にも集合にも無く watermark を超える番号（0 と未払い出しを含む）は
    /// `Unknown` で、`Complete` とは返さない。
    fn state_ex_of(&self, sequence: u64, classify: impl Fn(&G) -> GroupState) -> CompletionStateEx {
        if let Some(group) = self.pending.get(&sequence) {
            return match classify(group) {
                GroupState::Pending => CompletionStateEx::Pending,
                GroupState::Completed => CompletionStateEx::Complete,
                GroupState::Failed => CompletionStateEx::RuntimeError,
            };
        }
        if self.failed.contains(&sequence) {
            return CompletionStateEx::RuntimeError;
        }
        if sequence >= 1 && sequence <= self.watermark {
            CompletionStateEx::Complete
        } else {
            CompletionStateEx::Unknown
        }
    }
}

/// 開いている記録先の識別子と、その記録先に積んだ dispatch とバッファのコピー・クリアの記録の表。`CommandEncoder` の後始末の hook を兼ねる。
///
/// 記録は Objective-C の型を持たない plain な値なので `Send + Sync` で、記録先が device より長く生きても安全に使える。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct OpenEncoders {
    ids: Mutex<HashMap<u64, Vec<EncoderRecord>>>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl OpenEncoders {
    fn new() -> Self {
        Self {
            ids: Mutex::new(HashMap::new()),
        }
    }

    /// 表の錠を取る。更新は挿入・積み・削除だけなので、汚れていても中身を使う。
    fn lock(&self) -> MutexGuard<'_, HashMap<u64, Vec<EncoderRecord>>> {
        self.ids.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 渡された識別子が開いている表にあるかを、表を変えずに返す（0 は表に入らないので偽）。
    fn is_open(&self, id: u64) -> bool {
        self.lock().contains_key(&id)
    }

    /// 開いている記録先の記録を全部、投入せずに捨てる。`Drop` が使う。
    ///
    /// 表は錠の中で取り出し、記録の破棄は錠の外で行う。
    fn discard_all(&self) {
        let taken = std::mem::take(&mut *self.lock());
        drop(taken);
    }

    /// 開いている記録先の記録の列の末尾に `record` を積む。
    ///
    /// 開いていなければ（0 を含む）`InvalidArgument` で、表は変えない（記録先の項目は作らない）。
    fn record(&self, id: u64, record: impl Into<EncoderRecord>) -> Result<(), ContractError> {
        match self.lock().get_mut(&id) {
            Some(records) => {
                records.push(record.into());
                Ok(())
            }
            None => Err(ContractError::InvalidArgument(
                "encoder is not open on this device".into(),
            )),
        }
    }

    /// 渡された識別子が全部開いている表にあることを確かめ、あれば表から外して記録の列を渡した順に返す。
    ///
    /// 1 つでも無い（0 を含む）・同じ識別子が重複していれば `InvalidArgument` で、表は変えない。
    fn claim(&self, ids: &[u64]) -> Result<Vec<Vec<EncoderRecord>>, ContractError> {
        let mut open = self.lock();
        let mut seen = HashSet::with_capacity(ids.len());
        for id in ids {
            if !open.contains_key(id) || !seen.insert(*id) {
                return Err(ContractError::InvalidArgument(
                    "encoder is not open on this device".into(),
                ));
            }
        }
        Ok(ids
            .iter()
            .map(|id| open.remove(id).unwrap_or_default())
            .collect())
    }
}

impl __BackendSharedEncoderCloser for OpenEncoders {
    /// 投入されずに破棄された記録先を、積んだ記録ごと表から外す。無ければ何もしない。
    fn close(&self, id: u64) {
        self.lock().remove(&id);
    }
}

/// 使わない panic の中身を捨てる。中身の `Drop` が panic しても、そこから巻き戻らない。
///
/// 破棄で出た panic の中身も `forget` で捨てる（その破棄から呼び出し元へ巻き戻らないため。漏れるのは panic の中身だけで、
/// メモリ安全には触れない）。残りの callback を呼び切る経路と `Drop` の経路が、破棄で途切れないために通す。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn discard_panic(payload: Box<dyn std::any::Any + Send>) {
    if let Err(inner) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(payload))) {
        std::mem::forget(inner);
    }
}

/// 外した callback を全部呼ぶ。1 つが panic しても残りを呼び切り、最初の panic の中身を返す。
///
/// 各 callback を呼ぶ直前に `read_generation` で今の世代を読み直し、登録の世代がそれより小さければ、
/// 先に決めた状態に関わらず `Lost` を渡す。先の callback からロストに再入しても、表の外に出た後ろの登録が
/// 古い判定の `Complete` を受け取らないため。世代が等しいか大きければ、決めた状態のまま渡す。
///
/// 2 個目以降の panic の中身は `discard_panic` で捨てる（その破棄の panic でも残りを呼び切る）。
///
/// 錠を放してから呼ぶこと。呼ぶ側が駆動の呼び出しの最後に `resume_unwind` で再送出する
/// （`Drop` では捨てる）。取りこぼしと二重呼び出しを作らないため、各 callback は呼ぶ前にすでに表から外れている。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn run_callbacks<C>(
    ready: Vec<(C, u64, CompletionState)>,
    read_generation: impl Fn() -> u64,
    call: impl Fn(C, CompletionState),
) -> Option<Box<dyn std::any::Any + Send>> {
    let mut first_panic = None;
    for (callback, generation, state) in ready {
        let state = if generation < read_generation() {
            CompletionState::Lost
        } else {
            state
        };
        let outcome =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(callback, state)));
        if let Err(payload) = outcome {
            if first_panic.is_none() {
                first_panic = Some(payload);
            } else {
                discard_panic(payload);
            }
        }
    }
    first_panic
}

/// 表の錠を取る。毒化していても中身を使う（表は壊れない更新だけを行う）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn lock_table<G, C>(table: &Mutex<Submissions<G, C>>) -> MutexGuard<'_, Submissions<G, C>> {
    table.lock().unwrap_or_else(|e| e.into_inner())
}

/// 駆動の本体。回収して終端の登録を外すまでを錠の中で行い、錠を放してから `call` で 1 回ずつ呼ぶ。
///
/// 登録が空なら回収もしない。callback が panic しても残りを呼び切り、最後に最初の panic を
/// `resume_unwind` で伝える（利用者の callback の panic を伝えるもので、この関数自身は panic しない）。
#[cfg(test)]
fn drive_table<G, C>(
    table: &Mutex<Submissions<G, C>>,
    current_generation: u64,
    read_generation: impl Fn() -> u64,
    classify: impl Fn(&G) -> GroupState + Copy,
    call: impl Fn(C, CompletionState),
) {
    drive_table_with(
        table,
        current_generation,
        read_generation,
        classify,
        || {},
        call,
    );
}

/// `drive_table` に、`after_classify` を足したもの。登録がある表では、分類のあと callback を呼ぶ前に 1 回呼ぶ。
///
/// 分類で検出したロストを、callback を呼ぶ前にロストへ移して世代へ反映させるために使う（反映後は、取り出した
/// callback が `run_callbacks` の世代の比べで `Lost` になる）。`after_classify` が panic しても、取り出した
/// callback は呼び切ってから、その panic を最初に伝える。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn drive_table_with<G, C>(
    table: &Mutex<Submissions<G, C>>,
    current_generation: u64,
    read_generation: impl Fn() -> u64,
    classify: impl Fn(&G) -> GroupState + Copy,
    after_classify: impl Fn(),
    call: impl Fn(C, CompletionState),
) {
    let ready = {
        let mut subs = lock_table(table);
        if subs.callbacks.is_empty() {
            return;
        }
        subs.take_terminal(current_generation, classify)
    };
    let hook = std::panic::catch_unwind(std::panic::AssertUnwindSafe(after_classify));
    let callbacks = run_callbacks(ready, read_generation, call);
    match (hook, callbacks) {
        (Err(payload), Some(other)) => {
            discard_panic(other);
            std::panic::resume_unwind(payload);
        }
        (Err(payload), None) | (Ok(()), Some(payload)) => std::panic::resume_unwind(payload),
        (Ok(()), None) => {}
    }
}

/// ロストの後の掃き出し。世代が今と違う登録を外し、錠を放してから `Lost` で 1 回ずつ呼ぶ。
///
/// `drive_table` と同じく、callback が panic しても残りを呼び切り、最後に最初の panic を伝える。
/// 外した登録は表に残らないので、`drive_table` や `Drop` と二重に呼ばれない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn sweep_stale_table<G, C>(
    table: &Mutex<Submissions<G, C>>,
    current_generation: u64,
    call: impl Fn(C, CompletionState),
) {
    let ready = lock_table(table).take_stale(current_generation);
    if let Some(payload) = run_callbacks(ready, || current_generation, call) {
        std::panic::resume_unwind(payload);
    }
}

/// 登録の本体。終端ならその場で（錠を放してから）`call` で 1 回呼び、未完了なら表に積む。回収はしない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn register_table<G, C>(
    table: &Mutex<Submissions<G, C>>,
    sequence: u64,
    generation: u64,
    read_generation: impl Fn() -> u64,
    callback: C,
    classify: impl Fn(&G) -> GroupState,
    call: impl Fn(C, CompletionState),
) {
    // 世代の読みの例外: 呼び出した操作の読みではなく、表の錠の中で読み直す。ロストの掃き出しとすれ違うと、
    // 掃き出しの済んだ表へ古い世代の登録が残るため。ロストは世代を書いてから掃き出すので、錠の中の読みで抜けが無い。
    let ready = {
        let mut subs = lock_table(table);
        let current = read_generation();
        subs.register(sequence, generation, current, callback, classify)
    };
    if let Some((callback, state)) = ready {
        // 錠を放した後に世代が進んでいたら、決めた状態に関わらず `Lost` を渡す。
        let state = if generation < read_generation() {
            CompletionState::Lost
        } else {
            state
        };
        call(callback, state);
    }
}

/// `Drop` の本体。登録が残っていれば、その列を `wait` で待ってから、残りを `call` で 1 回ずつ呼ぶ。
///
/// `&mut` なので錠は取らない。callback の panic は捨てる（`Drop` から伝えない）。捨てる中身の破棄の panic も止める。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn finish_table<G, C>(
    subs: &mut Submissions<G, C>,
    current_generation: u64,
    wait: impl Fn(&G),
    classify: impl Fn(&G) -> GroupState + Copy,
    call: impl Fn(C, CompletionState),
) {
    if subs.callbacks.is_empty() {
        return;
    }
    subs.wait_registered(wait);
    let ready = subs.take_all(current_generation, classify);
    if let Some(payload) = run_callbacks(ready, || current_generation, call) {
        discard_panic(payload);
    }
}

/// `Drop` の待ち。投入済みの列を登録の有無に関わらず全部 `wait` で待ってから、`finish_table` で残りを呼ぶ。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn finish_all<G, C>(
    subs: &mut Submissions<G, C>,
    current_generation: u64,
    wait: impl Fn(&G),
    classify: impl Fn(&G) -> GroupState + Copy,
    call: impl Fn(C, CompletionState),
) {
    subs.wait_pending(&wait);
    finish_table(subs, current_generation, wait, classify, call);
}

/// 明示の破棄の順を固定する。`flush`（完了の callback を `Lost` で呼び切る）→ `wait`（投入済みの列を待つ）
/// → `notify`（ロストの通知）→ `release`（解放）を 1 回ずつ呼ぶ。
///
/// `flush` の panic の中身があればそれを、無ければ `notify` の中身を返す（呼ぶ側が解放の後に再送出する）。
/// 両方あるときは `notify` の中身を `discard_panic` で捨てる。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn destroy_in_order<D>(
    device: D,
    flush: impl FnOnce(&D) -> Option<Box<dyn std::any::Any + Send>>,
    wait: impl FnOnce(&D),
    notify: impl FnOnce(&D) -> Option<Box<dyn std::any::Any + Send>>,
    release: impl FnOnce(D),
) -> Option<Box<dyn std::any::Any + Send>> {
    let flushed = flush(&device);
    wait(&device);
    let notified = notify(&device);
    release(device);
    match (flushed, notified) {
        (Some(first), Some(second)) => {
            discard_panic(second);
            Some(first)
        }
        (Some(first), None) => Some(first),
        (None, other) => other,
    }
}

/// 終端の状態に寄せる。待ったあとでも `Pending` なら（起きないはずだが）失敗側の `Lost` にする。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn terminal_state(state: CompletionState) -> CompletionState {
    match state {
        CompletionState::Pending => CompletionState::Lost,
        done => done,
    }
}

/// `wait_blocking` が待ったあとの `poll` の値を結果に写す。
///
/// 失敗した投入は `DeviceLost` ではなく `BackendFailure`（この関数は `DeviceLost` を返さない。`wait_blocking` の `DeviceLost` は待つ前の照らしが返す）。
#[cfg(any(test, feature = "native-blocking-wait"))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn wait_result(state: CompletionState) -> Result<(), ContractError> {
    match state {
        CompletionState::Complete => Ok(()),
        CompletionState::Lost => Err(ContractError::BackendFailure {
            op: "wait_blocking",
            backend: BackendKind::Metal,
            detail: "the submission ended with an error".into(),
        }),
        CompletionState::Pending => Err(ContractError::BackendFailure {
            op: "wait_blocking",
            backend: BackendKind::Metal,
            detail: "submission is still pending after the wait".into(),
        }),
    }
}

/// 投入の記録の無い番号に `wait_blocking` が返す値。device に触らない。
#[cfg(any(test, feature = "native-blocking-wait"))]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn unissued_wait_error(requested: u64, last: u64) -> ContractError {
    ContractError::InvalidArgument(format!(
        "wait_blocking: sequence {requested} was not returned by submit on this device (last returned: {last})"
    ))
}

/// 空でない `wait` を、何も投入せずに `Unsupported` で拒む。device に触らない。
///
/// この段の Metal の背後実装は取り込み済みセマフォを待てない。`submit`・`submit_ex`・`submit_many` が共有する。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn reject_wait(op: &'static str, wait: &[ImportedSemaphoreHandle]) -> Result<(), ContractError> {
    if wait.is_empty() {
        Ok(())
    } else {
        Err(ContractError::Unsupported {
            op,
            backend: BackendKind::Metal,
        })
    }
}

/// 投入の印が、この device・この世代のものか照らす。device に触らない。
///
/// 別の device の印は `DeviceMismatch`、同じ device で世代が違う印は `DeviceLost`。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_token_owner(
    token: &SubmitToken,
    device_id: u64,
    generation: u64,
) -> Result<(), ContractError> {
    if token.__backend_device_id() != device_id {
        return Err(ContractError::DeviceMismatch);
    }
    if token.generation != generation {
        return Err(ContractError::DeviceLost {
            generation: token.generation,
        });
    }
    Ok(())
}

/// ロスト済みなら、呼んだ時点の世代を載せた `DeviceLost` を返す。device に触らない。
///
/// `MetalDevice::check_not_lost` が device の状態を渡して呼び、操作の先頭の照らしになる。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn lost_result(lost: bool, generation: u64) -> Result<(), ContractError> {
    if lost {
        return Err(ContractError::DeviceLost { generation });
    }
    Ok(())
}

/// `submit` が device に触る前に通す検査。`wait` だけを見る。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn precheck_submit(wait: &[ImportedSemaphoreHandle]) -> Result<(), ContractError> {
    reject_wait("submit(wait)", wait)
}

/// `submit_many` が device に触る前に通す検査。順は、`after` の各印の照合、空の列、`wait`。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn precheck_submit_many(
    command_count: usize,
    after: &[SubmitToken],
    wait: &[ImportedSemaphoreHandle],
    device_id: u64,
    generation: u64,
) -> Result<(), ContractError> {
    for token in after {
        check_token_owner(token, device_id, generation)?;
    }
    if command_count == 0 {
        return Err(ContractError::InvalidArgument(
            "submit_many requires at least one encoder".into(),
        ));
    }
    reject_wait("submit_many(wait)", wait)
}

/// 再利用の一覧に溜めるバッファの件数の上限（全 `byte_len` の合計）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const POOL_MAX_ENTRIES: usize = 16;

/// 再利用の一覧に溜めるバッファの大きさの合計（バイト）の上限。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const POOL_MAX_BYTES: u64 = 64 * 1024 * 1024;

/// 再利用の一覧に入るバッファ 1 本。`slot` は Metal のバッファごとに 1 度だけ払い出す識別子で、
/// 一覧を出入りしても変わらない（ハンドルの識別子とは別で、再利用のたびに新しいハンドルの識別子を払い出す）。
/// `G` は本物では Metal のバッファで、試験では偽の値を使う。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct PooledSlot<G> {
    slot: u64,
    buffer: G,
}

/// 同じ `byte_len` ごとの再利用の一覧。`device` の表の錠の中に置く。
///
/// 入れるバッファは呼び出し側が先に全バイトを 0 にしたものに限る（この部品は中身を見ない）。
/// 件数と大きさの合計に上限があり、超える分は入れずに呼び出し側へ返す（呼び出し側が解放する）。
/// 再利用の回数と、取り出した `slot` が直前に入れた `slot` と一致した回数を数える（試験が読む）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct SizePool<G> {
    by_len: BTreeMap<u64, Vec<PooledSlot<G>>>,
    entries: usize,
    bytes: u64,
    last_put_slot: Option<u64>,
    reuse_count: u64,
    slot_match_count: u64,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl<G> SizePool<G> {
    fn new() -> Self {
        Self {
            by_len: BTreeMap::new(),
            entries: 0,
            bytes: 0,
            last_put_slot: None,
            reuse_count: 0,
            slot_match_count: 0,
        }
    }

    /// 入れた後の件数と大きさの合計。上限を超える・計算があふれるときは `None`。
    fn next_totals(&self, byte_len: u64) -> Option<(usize, u64)> {
        let entries = self.entries.checked_add(1)?;
        let bytes = self.bytes.checked_add(byte_len)?;
        (entries <= POOL_MAX_ENTRIES && bytes <= POOL_MAX_BYTES).then_some((entries, bytes))
    }

    /// いま `byte_len` のバッファを入れられるか。呼び出し側がゼロ化の前に確かめる。
    /// 錠の外でゼロ化する間に状況が変わりうるので、`put` が改めて検査する。
    fn would_accept(&self, byte_len: u64) -> bool {
        self.next_totals(byte_len).is_some()
    }

    /// 入れる。上限に当たる（件数・大きさの合計・計算のあふれ）と、一覧を変えずに渡された値を返す。
    fn put(&mut self, byte_len: u64, slot: u64, buffer: G) -> Option<G> {
        let Some((next_entries, next_bytes)) = self.next_totals(byte_len) else {
            return Some(buffer);
        };
        self.entries = next_entries;
        self.bytes = next_bytes;
        self.last_put_slot = Some(slot);
        self.by_len
            .entry(byte_len)
            .or_default()
            .push(PooledSlot { slot, buffer });
        None
    }

    /// 同じ `byte_len` の一覧から 1 本取り出す。別の大きさは見ない。取り出せたら再利用の回数を数える。
    fn take(&mut self, byte_len: u64) -> Option<(u64, G)> {
        let list = self.by_len.get_mut(&byte_len)?;
        let PooledSlot { slot, buffer } = list.pop()?;
        if list.is_empty() {
            self.by_len.remove(&byte_len);
        }
        // 入れた分だけ引くので、あふれ・負にはならない。
        self.entries = self.entries.saturating_sub(1);
        self.bytes = self.bytes.saturating_sub(byte_len);
        self.reuse_count = self.reuse_count.saturating_add(1);
        if self.last_put_slot == Some(slot) {
            self.slot_match_count = self.slot_match_count.saturating_add(1);
        }
        Some((slot, buffer))
    }
}

/// バッファ 1 本を使っている投入の通し番号の組。使ったことが無ければ空。
///
/// 1 つのバッファを読むだけの投入どうしは、番号の順に終わるとは限らない。最後に使った番号だけを覚えると、
/// 先の投入が走っている間に「終わった」と答えうるので、終わったと分かっていない番号を全部覚える。
/// 終わった番号は次に `add` を呼ぶときに外すので、足した後の長さは、終わっていない投入の件数（足した番号を含む）を超えない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Default, PartialEq, Eq)]
struct InFlightUses {
    sequences: Vec<u64>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl InFlightUses {
    /// 使う投入の番号を足す。先に、終わっている番号を外す。同じ番号は 1 つだけ持つ。
    fn add(&mut self, sequence: u64, is_finished: impl Fn(u64) -> bool) {
        self.sequences.retain(|used| !is_finished(*used));
        if !self.sequences.contains(&sequence) {
            self.sequences.push(sequence);
        }
    }

    /// 使った投入が 1 つでも終わっていなければ真。読み書きの拒否（`check_not_in_use`）・`free`・保留の回収が共有する。
    fn in_use(&self, is_finished: impl Fn(u64) -> bool) -> bool {
        self.sequences.iter().any(|used| !is_finished(*used))
    }
}

/// 表から外したが、使った投入が終わっていないバッファの一覧。`device` の表の錠の中に置く。
///
/// 項目は、使っている投入の組と一緒に積んだ順に持つ。ゼロ化も再利用の一覧への回しも、この部品は行わない
/// （終わった項目を外して返し、続きは呼び出し側が錠の外で行う）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct PendingReleases<B> {
    items: Vec<(InFlightUses, B)>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl<B> PendingReleases<B> {
    fn new() -> Self {
        Self { items: Vec::new() }
    }

    /// 使っている投入の組つきで末尾へ積む。
    fn push(&mut self, uses: InFlightUses, item: B) {
        self.items.push((uses, item));
    }

    /// 使った投入が全部終わった項目を積んだ順に外して返す。残りは相対の順を保って残す（先頭で止めない）。
    fn take_finished(&mut self, is_finished: impl Fn(u64) -> bool) -> Vec<B> {
        let mut finished = Vec::new();
        let mut kept = Vec::new();
        for (uses, item) in self.items.drain(..) {
            if uses.in_use(&is_finished) {
                kept.push((uses, item));
            } else {
                finished.push(item);
            }
        }
        self.items = kept;
        finished
    }

    /// 積んである件数。項目ごとに 1 つ数える（同じ通し番号の項目も 1 つずつ）。
    fn len(&self) -> usize {
        self.items.len()
    }
}

/// 解放されたバッファを、ゼロ化してから再利用の一覧へ回す流れ。受け入れられなかったバッファを返す
/// （呼び出し側が解放する）。device に触らず、錠の取り方は呼び出し側の閉包に任せる。
///
/// 順は、`accepts(byte_len)` で一覧に入れられるか確かめる（入れられないならゼロ化せずに返す）、
/// `zero` でゼロ化する（失敗したら入れずに返す）、`put` で入れる（検査に当たれば返す）。
/// 一覧に入るのはゼロ化に成功したバッファだけになる。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn retire<B, E>(
    byte_len: u64,
    mut buffer: B,
    accepts: impl FnOnce(u64) -> bool,
    zero: impl FnOnce(&mut B) -> Result<(), E>,
    put: impl FnOnce(B) -> Option<B>,
) -> Option<B> {
    if !accepts(byte_len) {
        return Some(buffer);
    }
    if zero(&mut buffer).is_err() {
        return Some(buffer);
    }
    put(buffer)
}

/// 束縛のハンドルを表の項目と照らし、通ればバッファの実際の長さを返す。
///
/// ハンドルの世代が項目の世代と違うとき、またはハンドルの `size()` が `buffer_len` と違うときは `InvalidArgument`。
/// 世代、大きさの順に見る。device に触らない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_handle_record(
    handle_generation: u64,
    handle_size: u64,
    entry_generation: u64,
    buffer_len: u64,
) -> Result<u64, ContractError> {
    if handle_generation != entry_generation {
        return Err(ContractError::InvalidArgument(
            "buffer handle generation does not match the issued record".into(),
        ));
    }
    if handle_size != buffer_len {
        return Err(ContractError::InvalidArgument(
            "buffer handle size does not match the buffer length".into(),
        ));
    }
    Ok(buffer_len)
}

/// 引数の宣言を C8、C7、C4、C5、C6 の順に照らす。
///
/// `capacity(i)` は `bindings` の `i` 番目の束縛の容量（ハンドルの照合を含む）を返す。C4 の段で
/// 束縛の並びの順に引かれ、同じ位置は 2 回引かない。`capacity` が `Err` を返した束縛は、
/// その `Err` をそのまま返す。照らしが通ったときは、まだ引いていない位置もすべて引いてから `Ok(())` を返す。
/// C8・C7 に当たるときは `capacity` を 1 回も呼ばない。device に触らない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_declared_operands(
    declared: &[OperandSpec<'_>],
    bindings: &[OperandBinding],
    consts: &[OperandConstant<'_>],
    capacity: impl Fn(usize) -> Result<u64, ContractError>,
    max_buffer_bytes: u64,
) -> Result<(), ContractError> {
    let lens: RefCell<Vec<Option<u64>>> = RefCell::new(vec![None; bindings.len()]);
    let first_err: RefCell<Option<ContractError>> = RefCell::new(None);
    // 引いた結果を位置ごとに保持する。`capacity` を呼んでいる間は借用を持たない。
    let fetch = |pos: usize| -> Option<u64> {
        let known = lens.borrow().get(pos).copied().flatten();
        if known.is_some() {
            return known;
        }
        match capacity(pos) {
            Ok(len) => {
                if let Some(entry) = lens.borrow_mut().get_mut(pos) {
                    *entry = Some(len);
                }
                Some(len)
            }
            Err(e) => {
                let mut first = first_err.borrow_mut();
                if first.is_none() {
                    *first = Some(e);
                }
                None
            }
        }
    };
    let checked = validate_dispatch_operands(
        declared,
        bindings,
        consts,
        |b| {
            let Some(pos) = bindings.iter().position(|x| x.slot == b.slot) else {
                return Some(0);
            };
            // 照合に外れた束縛は容量 0 として C4 を落とし、下で照合のエラーを優先する。
            Some(fetch(pos).unwrap_or(0))
        },
        max_buffer_bytes,
    );
    let lookup_err = first_err.borrow_mut().take();
    if let Some(e) = lookup_err {
        return Err(e);
    }
    checked?;
    for pos in 0..bindings.len() {
        if fetch(pos).is_none() {
            break;
        }
    }
    let lookup_err = first_err.borrow_mut().take();
    match lookup_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// reflection が返すバッファ引数の要素の型。
///
/// `Struct` は構造体の引数、`Other` は上の 5 つにも `Struct` にも当たらない型の `MTLDataType` の値をそのまま持つ。
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReflectedDataType {
    Float,
    Half,
    UInt,
    Int,
    Bool,
    Struct,
    Other(u64),
}

/// reflection が返すバッファ引数のバイト長。0 は `Unchecked`、0 でなければ `Bytes`。
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReflectedSize {
    Bytes(u64),
    Unchecked,
}

/// reflection から読んだバッファ引数 1 つ（slot・バイト長・要素の型）。
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReflectedBuffer {
    slot: u32,
    size: ReflectedSize,
    data_type: ReflectedDataType,
}

/// パイプラインの reflection から読んだ値。
///
/// `argument_count` はバッファ以外も含む引数の数、`buffers` はバッファ引数の並び（slot の昇順）。
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct PipelineReflection {
    argument_count: usize,
    buffers: Vec<ReflectedBuffer>,
}

/// `DType` に対応する reflection の要素の型を返す。
///
/// `F32`→`Float`・`F16`→`Half`・`U32`→`UInt`・`I32`→`Int`・`Bool`→`Bool`。表に無い `DType` は `None`。
#[cfg_attr(not(test), allow(dead_code))]
fn expected_data_type(dtype: DType) -> Option<ReflectedDataType> {
    match dtype {
        DType::F32 => Some(ReflectedDataType::Float),
        DType::F16 => Some(ReflectedDataType::Half),
        DType::U32 => Some(ReflectedDataType::UInt),
        DType::I32 => Some(ReflectedDataType::Int),
        DType::Bool => Some(ReflectedDataType::Bool),
        _ => None,
    }
}

/// reflection の引数 1 つの index・バイト長・型から `ReflectedBuffer` を作る。
///
/// index が `u32`、バイト長が `u64` に収まらないときは `BackendFailure` を返す。
/// バイト長 0 は `ReflectedSize::Unchecked`、型は変えずに持つ。
#[cfg_attr(not(test), allow(dead_code))]
fn classify_reflected_buffer(
    index: usize,
    data_size: usize,
    data_type: ReflectedDataType,
) -> Result<ReflectedBuffer, ContractError> {
    let slot = u32::try_from(index).map_err(|_| ContractError::BackendFailure {
        op: "create_pipeline",
        backend: BackendKind::Metal,
        detail: "reflected argument index does not fit u32".into(),
    })?;
    let bytes = u64::try_from(data_size).map_err(|_| ContractError::BackendFailure {
        op: "create_pipeline",
        backend: BackendKind::Metal,
        detail: "reflected buffer size does not fit u64".into(),
    })?;
    let size = if bytes == 0 {
        ReflectedSize::Unchecked
    } else {
        ReflectedSize::Bytes(bytes)
    };
    Ok(ReflectedBuffer {
        slot,
        size,
        data_type,
    })
}

/// 書き出したファイルを読むときの上限のバイト数。
#[cfg(feature = "artifact-inspection")]
#[cfg_attr(not(test), allow(dead_code))]
const ARTIFACT_READ_LIMIT: u64 = 1 << 28;

/// 絶対・UTF-8・空でないパスを `&str` にして返す。外れれば `InvalidArgument`。
#[cfg(feature = "artifact-inspection")]
#[cfg_attr(not(test), allow(dead_code))]
fn artifact_path_str(path: &std::path::Path) -> Result<&str, ContractError> {
    if path.as_os_str().is_empty() {
        return Err(ContractError::InvalidArgument(
            "artifact path is empty".into(),
        ));
    }
    if !path.is_absolute() {
        return Err(ContractError::InvalidArgument(
            "artifact path must be absolute".into(),
        ));
    }
    path.to_str()
        .ok_or_else(|| ContractError::InvalidArgument("artifact path is not valid UTF-8".into()))
}

/// 通常のファイル（シンボリックリンクでない）で、長さが 1 以上 `limit` 以下のときだけ中身を返す。
/// 外れれば `ArtifactRejected { kind: "binary-archive" }`。
#[cfg(feature = "artifact-inspection")]
#[cfg_attr(not(test), allow(dead_code))]
fn read_written_artifact(path: &std::path::Path, limit: u64) -> Result<Vec<u8>, ContractError> {
    use std::io::Read as _;

    let rejected = |reason: String| ContractError::ArtifactRejected {
        kind: "binary-archive",
        reason,
    };
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|e| rejected(format!("cannot inspect written artifact: {e}")))?;
    if !metadata.file_type().is_file() {
        return Err(rejected("written artifact is not a regular file".into()));
    }
    if metadata.len() == 0 {
        return Err(rejected("written artifact is empty".into()));
    }
    if metadata.len() > limit {
        return Err(rejected(format!("written artifact exceeds {limit} bytes")));
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        // FIFO への差し替えで open が停止しないよう O_NONBLOCK で、シンボリックリンクを
        // open と不可分に拒否するよう O_NOFOLLOW で開く。値は libc の定数（外部依存を足さないため直書き）。
        #[cfg(all(target_os = "linux", any(target_arch = "arm", target_arch = "aarch64")))]
        options.custom_flags(0o4000 | 0o100_000);
        #[cfg(all(
            target_os = "linux",
            not(any(target_arch = "arm", target_arch = "aarch64"))
        ))]
        options.custom_flags(0o4000 | 0o400_000);
        #[cfg(target_os = "macos")]
        options.custom_flags(0x4 | 0x100);
    }
    let file = options
        .open(path)
        .map_err(|e| rejected(format!("cannot open written artifact: {e}")))?;
    let opened = file
        .metadata()
        .map_err(|e| rejected(format!("cannot inspect opened artifact: {e}")))?;
    if !opened.file_type().is_file() {
        return Err(rejected("written artifact is not a regular file".into()));
    }
    // 検査の後に open までの間でシンボリックリンク等へ差し替えられていないことを、
    // 開いたハンドルと開いた直後のパス（リンクを辿らない）の同一性で確かめる。
    let after = std::fs::symlink_metadata(path)
        .map_err(|e| rejected(format!("cannot re-inspect written artifact: {e}")))?;
    if !after.file_type().is_file() {
        return Err(rejected("written artifact is not a regular file".into()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if opened.dev() != after.dev() || opened.ino() != after.ino() {
            return Err(rejected("written artifact changed while opening".into()));
        }
    }
    if opened.len() == 0 || opened.len() > limit {
        return Err(rejected(
            "written artifact size changed while opening".into(),
        ));
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| rejected(format!("cannot read written artifact: {e}")))?;
    match u64::try_from(bytes.len()) {
        Ok(0) => Err(rejected("written artifact is empty".into())),
        Ok(n) if n <= limit => Ok(bytes),
        _ => Err(rejected(format!("written artifact exceeds {limit} bytes"))),
    }
}

/// 描画先の表。識別子を 1 から払い出し、資源を識別子で引く。`MetalDevice` の描画先の置き場。
///
/// 識別子は再利用しない（`remove` の後も戻さない）。device に触らない純粋な部品なので、Linux でも試験が流れる。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct TargetTable<T> {
    /// 次に払い出す識別子。1 から始まる。
    next_id: u64,
    /// 識別子から資源への表。
    map: HashMap<u64, T>,
}

#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl<T> TargetTable<T> {
    /// 空の表を作る。
    fn new() -> Self {
        Self {
            next_id: 1,
            map: HashMap::new(),
        }
    }

    /// 資源を入れて識別子を返す。識別子が尽きたときは表を変えず、渡した資源をそのまま返す。
    fn try_insert(&mut self, resource: T) -> Result<u64, T> {
        let id = self.next_id;
        match id.checked_add(1) {
            Some(next) => self.next_id = next,
            None => return Err(resource),
        }
        self.map.insert(id, resource);
        Ok(id)
    }

    /// 資源を入れて識別子を返す。識別子が尽きたときは `None` で、表を変えず、渡した資源は落とす。
    fn insert(&mut self, resource: T) -> Option<u64> {
        self.try_insert(resource).ok()
    }

    /// 識別子の資源を表から外して返す。無ければ `None`。
    fn remove(&mut self, id: u64) -> Option<T> {
        self.map.remove(&id)
    }
}

/// 描画先の作成の入力を、下位の呼び出しの前に照らし、色と深度のバイト数を返す。
///
/// 大きさの検査 `validate_offscreen_target_size`（`docs/offscreen-target-check.md`。TASK-374）、色のバイト数、
/// 深度があれば深度のバイト数の順に、共通の crate の関数をそのまま呼ぶ。エラーはその値のまま返す。
/// `create_offscreen_target`・`create_offscreen_target_with_depth` が Metal の呼び出しの前に通す。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn offscreen_target_plan(
    width: u32,
    height: u32,
    max_texture_size: u32,
    color: fandhe_silicon_core::graphics::PixelFormat,
    depth: Option<fandhe_silicon_core::graphics::DepthFormat>,
) -> Result<(u64, Option<u64>), ContractError> {
    use fandhe_silicon_core::graphics::{
        offscreen_target_bytes, pixel_format_bytes, validate_offscreen_target_size,
    };
    if let Some(depth) = depth {
        let (color_bytes, depth_bytes) =
            offscreen_pair_plan(width, height, max_texture_size, color, depth)?;
        return Ok((color_bytes, Some(depth_bytes)));
    }
    validate_offscreen_target_size(width, height, max_texture_size)?;
    let color_bytes = offscreen_target_bytes(width, height, pixel_format_bytes(color))?;
    Ok((color_bytes, None))
}

/// 色と深度の組の `offscreen_target_plan`。照らす順は同じで、深度のバイト数が必ずある（TASK-382 のポインタ）。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn offscreen_pair_plan(
    width: u32,
    height: u32,
    max_texture_size: u32,
    color: fandhe_silicon_core::graphics::PixelFormat,
    depth: fandhe_silicon_core::graphics::DepthFormat,
) -> Result<(u64, u64), ContractError> {
    use fandhe_silicon_core::graphics::{
        depth_format_bytes, offscreen_target_bytes, pixel_format_bytes,
        validate_offscreen_target_size,
    };
    validate_offscreen_target_size(width, height, max_texture_size)?;
    let color_bytes = offscreen_target_bytes(width, height, pixel_format_bytes(color))?;
    let depth_bytes = offscreen_target_bytes(width, height, depth_format_bytes(depth))?;
    Ok((color_bytes, depth_bytes))
}

/// 照らし終えた描画先 1 つの内容の置き場（TASK-382 のポインタ）。
///
/// `CheckedTarget` のフィールドはこの module の外から書けない。作る口は、入力の計画を通す `color` と `color_and_depth` だけで、
/// 照らしていない幅・高さから作る経路は無い。device に触らないので Linux の試験でも確かめる。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod checked_target {
    use super::{ContractError, offscreen_pair_plan, offscreen_target_plan};
    use fandhe_silicon_core::graphics::{DepthFormat, PixelFormat};

    /// 描画先の役割と形式。下位の形式と用途への写しが受ける。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum TargetFormat {
        Color(PixelFormat),
        Depth(DepthFormat),
    }

    /// 照らし終えた描画先 1 つの内容。`F` は下位の形式（Metal では画素の形式と用途）。
    #[derive(Debug, PartialEq, Eq)]
    pub(super) struct CheckedTarget<F> {
        format: F,
        width: u32,
        height: u32,
        requested_bytes: u64,
    }

    impl<F> CheckedTarget<F> {
        /// 色の描画先 1 つを照らして作る。大きさ、バイト数、形式の写し（`map`）の順に照らし、エラーはそのまま返す。
        pub(super) fn color(
            (width, height): (u32, u32),
            max_texture_size: u32,
            color: PixelFormat,
            map: impl Fn(TargetFormat) -> Result<F, ContractError>,
        ) -> Result<Self, ContractError> {
            let (requested_bytes, _) =
                offscreen_target_plan(width, height, max_texture_size, color, None)?;
            Ok(Self {
                format: map(TargetFormat::Color(color))?,
                width,
                height,
                requested_bytes,
            })
        }

        /// 色と深度の描画先の組を照らして作る。順は `color` と同じで、形式は色、深度の順に写す。
        pub(super) fn color_and_depth(
            (width, height): (u32, u32),
            max_texture_size: u32,
            color: PixelFormat,
            depth: DepthFormat,
            map: impl Fn(TargetFormat) -> Result<F, ContractError>,
        ) -> Result<(Self, Self), ContractError> {
            let (color_bytes, depth_bytes) =
                offscreen_pair_plan(width, height, max_texture_size, color, depth)?;
            let color = Self {
                format: map(TargetFormat::Color(color))?,
                width,
                height,
                requested_bytes: color_bytes,
            };
            let depth = Self {
                format: map(TargetFormat::Depth(depth))?,
                width,
                height,
                requested_bytes: depth_bytes,
            };
            Ok((color, depth))
        }

        /// 下位の形式。
        pub(super) fn format(&self) -> &F {
            &self.format
        }

        /// 1 以上・上限以下に照らした幅。
        pub(super) fn width(&self) -> u32 {
            self.width
        }

        /// 1 以上・上限以下に照らした高さ。
        pub(super) fn height(&self) -> u32 {
            self.height
        }

        /// この描画先の形式の 1 画素のバイト数 × 幅 × 高さ。`AllocationFailed` に載せる。
        pub(super) fn requested_bytes(&self) -> u64 {
            self.requested_bytes
        }
    }
}

/// 描画先の作成の 2 つの口が、Metal の作成の前に通す照らしの順（TASK-382 のポインタ）。
/// 記録先の作成（`create_render_encoder`）も、描画先を引く前に同じ順で通す。
///
/// ロストの照らし、callback の駆動と払い出しの世代の読み取り、もう 1 度のロストの照らし、入力の計画（`plan`）の順に呼ぶ。
/// 駆動は利用者の callback を呼ぶので、その中のロストを 2 回目の照らしで見る。どれかが失敗したら、その値をそのまま返し、後は呼ばない。
/// 返すのは駆動の後の世代と計画。device に触らないので Linux の試験でも確かめる。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn offscreen_target_request<P>(
    check_not_lost: impl Fn() -> Result<(), ContractError>,
    drive_and_generation: impl FnOnce() -> u64,
    plan: impl FnOnce() -> Result<P, ContractError>,
) -> Result<(u64, P), ContractError> {
    check_not_lost()?;
    let generation = drive_and_generation();
    check_not_lost()?;
    Ok((generation, plan()?))
}

/// 描画先の資源を 1 つ作って表に入れ、識別子を返す（TASK-382 のポインタ）。
///
/// 作れなかった場合（`create` が `None`。`insert` は呼ばない）と、識別子が尽きた場合（`insert` が `None`）は、
/// `requested_bytes` をそのまま載せた `AllocationFailed`。色と深度が、それぞれの形式のバイト数を渡して使う。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn create_target<T>(
    requested_bytes: u64,
    create: impl FnOnce() -> Option<T>,
    insert: impl FnOnce(T) -> Option<u64>,
) -> Result<u64, ContractError> {
    create()
        .and_then(insert)
        .ok_or(ContractError::AllocationFailed { requested_bytes })
}

/// 色の描画先を作り、続けて深度の描画先を作る。深度が失敗したら色を片づけてから深度のエラーを返す。
///
/// 色が失敗したときは深度の閉包も `release_color` も呼ばない。`release_color` は色の handle を 1 回だけ受ける。
/// `create_offscreen_target_with_depth` が使い、device に触らないので Linux の試験でも確かめる。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn create_pair_or_release<E>(
    create_color: impl FnOnce() -> Result<RenderTargetHandle, E>,
    create_depth: impl FnOnce(&RenderTargetHandle) -> Result<RenderTargetHandle, E>,
    release_color: impl FnOnce(RenderTargetHandle),
) -> Result<(RenderTargetHandle, RenderTargetHandle), E> {
    let color = create_color()?;
    match create_depth(&color) {
        Ok(depth) => Ok((color, depth)),
        Err(error) => {
            release_color(color);
            Err(error)
        }
    }
}

/// 記録先に渡された描画先の、表から引いた事実（TASK-843 のポインタ）。handle の欄ではなく表の値を使う。
#[cfg(feature = "graphics")]
#[cfg_attr(any(not(target_os = "macos"), not(test)), allow(dead_code))]
#[derive(Clone, Debug, PartialEq)]
struct TargetFacts {
    /// 描画先の識別子。
    id: u64,
    /// 幅（画素）。
    width: u32,
    /// 高さ（画素）。
    height: u32,
    /// 深度の設定。色の描画先は `None`、深度の描画先は作成のときに渡された値。
    depth: Option<fandhe_silicon_core::graphics::DepthConfig>,
}

/// 記録先に渡す描画先の役割。エラーの文に載せる名前を持つ。
#[cfg(feature = "graphics")]
#[cfg_attr(any(not(target_os = "macos"), not(test)), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TargetRole {
    Color,
    Depth,
}

#[cfg(feature = "graphics")]
#[cfg_attr(any(not(target_os = "macos"), not(test)), allow(dead_code))]
impl TargetRole {
    /// エラーの文に載せる名前。
    fn name(self) -> &'static str {
        match self {
            Self::Color => "color",
            Self::Depth => "depth",
        }
    }
}

/// 描画先 1 つを表から引く。device の識別子が自 device と違えば `DeviceMismatch`（`find` は呼ばない）、
/// 表に無ければ操作の名前と役割の名前を載せた `InvalidArgument`。
#[cfg(feature = "graphics")]
#[cfg_attr(any(not(target_os = "macos"), not(test)), allow(dead_code))]
fn resolve_render_target(
    op: &'static str,
    role: TargetRole,
    handle_device_id: u64,
    own_device_id: u64,
    id: u64,
    find: impl FnOnce(u64) -> Option<TargetFacts>,
) -> Result<TargetFacts, ContractError> {
    if handle_device_id != own_device_id {
        return Err(ContractError::DeviceMismatch);
    }
    find(id).ok_or_else(|| {
        ContractError::InvalidArgument(format!(
            "{op}: {} render target is not in this device's table",
            role.name()
        ))
    })
}

/// 色だけを受ける記録先の描画先を照らす。深度の設定を持つ描画先は `InvalidArgument`。
#[cfg(feature = "graphics")]
#[cfg_attr(any(not(target_os = "macos"), not(test)), allow(dead_code))]
fn check_color_target(op: &'static str, color: &TargetFacts) -> Result<(), ContractError> {
    if color.depth.is_some() {
        return Err(ContractError::InvalidArgument(format!(
            "{op}: the color render target is a depth target"
        )));
    }
    Ok(())
}

/// 色と深度の組を照らす。色が深度の設定を持つ、深度が深度の設定を持たない、同じ描画先、大きさの違い、の順に当て、
/// 最初に当たった原因だけを `InvalidArgument` で返す。
#[cfg(feature = "graphics")]
#[cfg_attr(any(not(target_os = "macos"), not(test)), allow(dead_code))]
fn check_color_and_depth_targets(
    op: &'static str,
    color: &TargetFacts,
    depth: &TargetFacts,
) -> Result<(), ContractError> {
    let cause = if color.depth.is_some() {
        "the color render target is a depth target"
    } else if depth.depth.is_none() {
        "the depth render target has no depth configuration"
    } else if color.id == depth.id {
        "the color and depth render targets are the same target"
    } else if color.width != depth.width || color.height != depth.height {
        "the color and depth render targets differ in size"
    } else {
        return Ok(());
    };
    Err(ContractError::InvalidArgument(format!("{op}: {cause}")))
}

/// `create_render_encoder` が使う消去の色。
#[cfg(feature = "graphics")]
#[cfg_attr(any(not(target_os = "macos"), not(test)), allow(dead_code))]
const DEFAULT_CLEAR_COLOR: [f32; 4] = [0.02, 0.02, 0.03, 1.0];

/// 消去の色の各成分を `f64` へ広げる（下位の API の色の型へ渡す形）。値の検査はしない。
#[cfg(feature = "graphics")]
#[cfg_attr(any(not(target_os = "macos"), not(test)), allow(dead_code))]
fn clear_color_f64(c: [f32; 4]) -> [f64; 4] {
    c.map(f64::from)
}

/// 描画のパイプラインの、入力を渡す段。エラーの文に段の名前を載せるために使う（TASK-842 のポインタ）。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RenderStage {
    Vertex,
    Fragment,
}

#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl RenderStage {
    /// エラーの文に載せる段の名前。
    fn name(self) -> &'static str {
        match self {
            RenderStage::Vertex => "vertex",
            RenderStage::Fragment => "fragment",
        }
    }

    /// compute と分け合う部品（入力の分類・定数の検査・`compile_function`）のエラーを、描画の入口のエラーに写す。
    ///
    /// 部品は `op` に `create_pipeline` を載せるので、`Unsupported`・`BackendFailure` の `op` を呼ばれた操作の名前に替える。
    /// `ArtifactRejected` の理由・`BackendFailure` の詳細・`InvalidArgument` の文は、頭に段の名前を付ける（`kind` は変えない）。ほかの値はそのまま返す。
    fn map_error(self, op: &'static str, error: ContractError) -> ContractError {
        let stage = self.name();
        match error {
            ContractError::Unsupported { backend, .. } => {
                ContractError::Unsupported { op, backend }
            }
            ContractError::BackendFailure {
                backend, detail, ..
            } => ContractError::BackendFailure {
                op,
                backend,
                detail: format!("{stage} stage: {detail}"),
            },
            ContractError::ArtifactRejected { kind, reason } => ContractError::ArtifactRejected {
                kind,
                reason: format!("{stage} stage: {reason}"),
            },
            ContractError::InvalidArgument(message) => {
                ContractError::InvalidArgument(format!("{stage} stage: {message}"))
            }
            other => other,
        }
    }

    /// 入口の関数の種類が段と合わないときのエラー。
    fn wrong_function_kind(self) -> ContractError {
        let stage = self.name();
        ContractError::ArtifactRejected {
            kind: "msl",
            reason: format!("{stage} stage: entry point is not a {stage} function"),
        }
    }
}

/// 描画のパイプラインの作成の入力を、頂点とフラグメントの両方とも、下位の呼び出しの前に照らす。
///
/// 頂点の分類とコンパイルのオプション、フラグメントの同じもの、`slots` の重複、頂点の function constant、
/// フラグメントの function constant の順。2 つの段の入力の variant が違っていても通る。
/// `create_render_pipeline`・`create_render_pipeline_with_depth` が Metal の呼び出しの前に通す。device に触らない。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn check_render_inputs(
    op: &'static str,
    vs: &PipelineInput<'_>,
    fs: &PipelineInput<'_>,
    slots: &[u32],
) -> Result<(), ContractError> {
    let constants_of = |stage: RenderStage, input| {
        classify_pipeline_input(input)
            .and_then(|(_, _, constants, _)| compile_plan(input).map(|_| constants))
            .map_err(|e| stage.map_error(op, e))
    };
    let vertex = constants_of(RenderStage::Vertex, vs)?;
    let fragment = constants_of(RenderStage::Fragment, fs)?;
    check_unique_slots(slots)?;
    for (stage, constants) in [
        (RenderStage::Vertex, vertex),
        (RenderStage::Fragment, fragment),
    ] {
        prepare_constants(constants).map_err(|e| stage.map_error(op, e))?;
    }
    Ok(())
}

/// テクスチャの作成で受ける 3 次元の 1 辺の上限。`create_texture` の作成の検査に渡す。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAX_TEXTURE_DIMENSION_3D: u32 = 2048;

/// テクスチャの作成で受ける配列の層数の上限。`create_texture` の作成の検査に渡す。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAX_TEXTURE_ARRAY_LAYERS: u32 = 2048;

/// テクスチャの作成で受けるマルチサンプルのサンプル数。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const TEXTURE_MULTISAMPLE_COUNT: u32 = 4;

/// Metal のテクスチャの種類（`MTLTextureType` の 5 つの値に当たる）。`texture_plan` が選ぶ。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextureKind {
    /// 1 次元。
    D1,
    /// 2 次元・1 層・1 サンプル。
    D2,
    /// 2 次元・2 層以上・1 サンプル。
    D2Array,
    /// 2 次元・1 層・2 サンプル以上。
    D2Multisample,
    /// 3 次元。
    D3,
}

/// Metal に渡す用途の旗と置き場の選び。`texture_plan` が記述子の用途と `view_formats` から作る。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct TextureUsagePlan {
    /// `ShaderRead` を付ける（`TEXTURE_BINDING`・`STORAGE_BINDING`）。
    shader_read: bool,
    /// `ShaderWrite` を付ける（`STORAGE_BINDING`）。
    shader_write: bool,
    /// `RenderTarget` を付ける（`RENDER_ATTACHMENT`）。
    render_target: bool,
    /// `PixelFormatView` を付ける（`view_formats` に元と違う形式がある）。
    pixel_format_view: bool,
    /// 置き場を `Memoryless` にする（`TRANSIENT_ATTACHMENT`）。偽なら `Private`。
    memoryless: bool,
}

/// `create_texture` が Metal を呼ぶ前に作る計画。値はどれも作成の検査を通った記述子から作る。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TexturePlan {
    /// テクスチャの種類。
    kind: TextureKind,
    /// 幅。1 以上。
    width: usize,
    /// 高さ。1 以上（1 次元は 1）。
    height: usize,
    /// 奥行き。1 以上（3 次元のほかは 1）。
    depth: usize,
    /// 配列の長さ。1 以上（2 次元の配列のほかは 1）。
    array_length: usize,
    /// mip の段数。1 以上。
    mip_level_count: usize,
    /// サンプル数。1 か `TEXTURE_MULTISAMPLE_COUNT`。
    sample_count: usize,
    /// 用途の旗と置き場。
    usage: TextureUsagePlan,
    /// Metal が作れなかったときに `AllocationFailed` に載せるバイト数（mip 0 の全部の層・サンプル）。
    requested_bytes: u64,
}

/// 形式ごとに、受ける用途・4 サンプルのマルチサンプルを受けるか・1 テクセルのバイト数を返す。
///
/// 値は wgpu 30.0.1 の `TextureFormat::guaranteed_format_features` を機能なしで引いた用途と
/// `MULTISAMPLE_X4` の有無で、使うのに機能の要らない形式だけを持つ。`None` の形式はこの背後実装が作らない。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn texture_format_floor(format: TextureFormat) -> Option<(TextureUsage, bool, u64)> {
    use TextureFormat as F;
    let basic = TextureUsage::COPY_SRC | TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING;
    let attachment = basic | TextureUsage::RENDER_ATTACHMENT | TextureUsage::TRANSIENT_ATTACHMENT;
    let storage = basic | TextureUsage::STORAGE_BINDING;
    let all = attachment | TextureUsage::STORAGE_BINDING;
    let row = match format {
        F::R8Unorm | F::R8Uint | F::R8Sint | F::Stencil8 => (attachment, true, 1),
        F::R8Snorm => (basic, false, 1),
        F::R16Uint
        | F::R16Sint
        | F::R16Float
        | F::Rg8Unorm
        | F::Rg8Uint
        | F::Rg8Sint
        | F::Depth16Unorm => (attachment, true, 2),
        F::Rg8Snorm => (basic, false, 2),
        F::R32Uint | F::R32Sint => (all, false, 4),
        F::R32Float | F::Rgba8Unorm | F::Rgba8Uint | F::Rgba8Sint => (all, true, 4),
        F::Rg16Uint
        | F::Rg16Sint
        | F::Rg16Float
        | F::Rgba8UnormSrgb
        | F::Bgra8Unorm
        | F::Bgra8UnormSrgb
        | F::Rgb10a2Uint
        | F::Rgb10a2Unorm
        | F::Depth24Plus
        | F::Depth32Float => (attachment, true, 4),
        F::Rgba8Snorm => (storage, false, 4),
        F::Rgb9e5Ufloat => (basic, false, 4),
        F::Rg11b10Ufloat => (basic, true, 4),
        F::Rg32Uint | F::Rg32Sint | F::Rg32Float => (all, false, 8),
        F::Rgba16Uint | F::Rgba16Sint | F::Rgba16Float => (all, true, 8),
        F::Depth24PlusStencil8 => (attachment, true, 8),
        F::Rgba32Uint | F::Rgba32Sint | F::Rgba32Float => (all, false, 16),
        _ => return None,
    };
    Some(row)
}

/// テクスチャの作成の記述子を、Metal を呼ぶ前に照らして計画にする。device に触らない。
///
/// 共通の crate の作成の検査 `validate_texture_descriptor` を、1 次元・2 次元の上限 `max_texture_size`、
/// 3 次元の上限 `MAX_TEXTURE_DIMENSION_3D`、層数の上限 `MAX_TEXTURE_ARRAY_LAYERS` で先に通し、そのエラーは値のまま返す。
/// 続けて、この背後実装が作る範囲の外の記述子を `Unsupported` で返す: Apple の GPU family を捕捉していない device、
/// `texture_format_floor` に無い形式、その形式の受ける用途の外の用途、2 以上のサンプル数で
/// `TEXTURE_MULTISAMPLE_COUNT` でないか・形式が受けないか・層数が 2 以上のもの。`create_texture` が使う。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn texture_plan(
    desc: &TextureDescriptor<'_>,
    max_texture_size: u32,
    apple_family: Option<u8>,
) -> Result<TexturePlan, ContractError> {
    validate_texture_descriptor(
        desc,
        max_texture_size,
        max_texture_size,
        MAX_TEXTURE_DIMENSION_3D,
        MAX_TEXTURE_ARRAY_LAYERS,
    )?;
    let unsupported = || ContractError::Unsupported {
        op: "create_texture",
        backend: BackendKind::Metal,
    };
    if apple_family.is_none() {
        return Err(unsupported());
    }
    let (allowed, multisample, texel_bytes) =
        texture_format_floor(desc.format).ok_or_else(unsupported)?;
    if !allowed.contains(desc.usage) {
        return Err(unsupported());
    }
    let layers = desc.size.depth_or_array_layers;
    if desc.sample_count > 1
        && (desc.sample_count != TEXTURE_MULTISAMPLE_COUNT || !multisample || layers > 1)
    {
        return Err(unsupported());
    }
    let kind = match desc.dimension {
        TextureDimension::D1 => TextureKind::D1,
        TextureDimension::D2 if desc.sample_count > 1 => TextureKind::D2Multisample,
        TextureDimension::D2 if layers > 1 => TextureKind::D2Array,
        TextureDimension::D2 => TextureKind::D2,
        TextureDimension::D3 => TextureKind::D3,
        _ => return Err(unsupported()),
    };
    let (depth, array_length) = match kind {
        TextureKind::D3 => (layers, 1),
        TextureKind::D2Array => (1, layers),
        _ => (1, 1),
    };
    let usage = TextureUsagePlan {
        shader_read: desc.usage.contains(TextureUsage::TEXTURE_BINDING)
            || desc.usage.contains(TextureUsage::STORAGE_BINDING),
        shader_write: desc.usage.contains(TextureUsage::STORAGE_BINDING),
        render_target: desc.usage.contains(TextureUsage::RENDER_ATTACHMENT),
        pixel_format_view: desc.view_formats.iter().any(|f| *f != desc.format),
        memoryless: desc.usage.contains(TextureUsage::TRANSIENT_ATTACHMENT),
    };
    let too_large =
        || ContractError::InvalidArgument("texture size in bytes overflows u64".to_string());
    let requested_bytes = u64::from(desc.size.width)
        .checked_mul(u64::from(desc.size.height))
        .and_then(|v| v.checked_mul(u64::from(layers)))
        .and_then(|v| v.checked_mul(u64::from(desc.sample_count)))
        .and_then(|v| v.checked_mul(texel_bytes))
        .ok_or_else(too_large)?;
    let to_usize = |v: u32| {
        usize::try_from(v).map_err(|_| {
            ContractError::InvalidArgument(format!("texture value does not fit in usize: {v}"))
        })
    };
    Ok(TexturePlan {
        kind,
        width: to_usize(desc.size.width)?,
        height: to_usize(desc.size.height)?,
        depth: to_usize(depth)?,
        array_length: to_usize(array_length)?,
        mip_level_count: to_usize(desc.mip_level_count)?,
        sample_count: to_usize(desc.sample_count)?,
        usage,
        requested_bytes,
    })
}

/// 描画先の部品（`TargetTable`・`offscreen_target_plan`・`create_pair_or_release`）の単体試験。device に触らない。
#[cfg(all(test, feature = "graphics"))]
mod offscreen_target_tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::*;
    use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, PixelFormat};

    const MAX: u32 = 16384;

    /// `Drop` の回数を数える資源。
    struct Counted(Rc<Cell<u32>>);

    impl Drop for Counted {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    fn handle(id: u64) -> RenderTargetHandle {
        RenderTargetHandle::__backend_new(1, id, 1)
    }

    #[test]
    fn plan_rejects_zero_and_over_limit_sizes() {
        for (w, h) in [(0, 720), (1280, 0), (MAX + 1, 1), (1, MAX + 1)] {
            assert!(matches!(
                offscreen_target_plan(w, h, MAX, PixelFormat::Rgba8Unorm, None),
                Err(ContractError::InvalidArgument(_))
            ));
            assert!(matches!(
                offscreen_target_plan(
                    w,
                    h,
                    MAX,
                    PixelFormat::Rgba8Unorm,
                    Some(DepthFormat::Depth32Float)
                ),
                Err(ContractError::InvalidArgument(_))
            ));
        }
    }

    #[test]
    fn plan_accepts_the_exact_limit_and_returns_byte_counts() {
        let plan = offscreen_target_plan(
            MAX,
            MAX,
            MAX,
            PixelFormat::Rgba32Float,
            Some(DepthFormat::Depth32Float),
        );
        assert_eq!(
            plan.unwrap(),
            (
                u64::from(MAX) * u64::from(MAX) * 16,
                Some(u64::from(MAX) * u64::from(MAX) * 4)
            )
        );
    }

    #[test]
    fn plan_returns_the_color_bytes_without_depth() {
        assert_eq!(
            offscreen_target_plan(1280, 720, MAX, PixelFormat::Rgba8Unorm, None).unwrap(),
            (3_686_400, None)
        );
    }

    #[test]
    fn table_issues_ids_from_one_and_never_reuses_them() {
        let mut table = TargetTable::new();
        assert_eq!(table.insert('a'), Some(1));
        assert_eq!(table.insert('b'), Some(2));
        assert_eq!(table.remove(2), Some('b'));
        assert_eq!(table.remove(2), None);
        assert_eq!(table.insert('c'), Some(3));
        assert_eq!(table.map.len(), 2);
    }

    #[test]
    fn try_insert_exhaustion_returns_the_resource_and_leaves_the_table_unchanged() {
        let mut table = TargetTable::new();
        table.next_id = u64::MAX;
        assert_eq!(table.try_insert('a'), Err('a'));
        assert!(table.map.is_empty());
        assert_eq!(table.next_id, u64::MAX);
        let mut table = TargetTable::new();
        assert_eq!(table.try_insert('a'), Ok(1));
        assert_eq!(table.next_id, 2);
    }

    #[test]
    fn table_exhaustion_leaves_the_table_unchanged_and_drops_the_resource_once() {
        let drops = Rc::new(Cell::new(0));
        let mut table = TargetTable::new();
        table.next_id = u64::MAX;
        assert_eq!(table.insert(Counted(drops.clone())), None);
        assert_eq!(drops.get(), 1);
        assert!(table.map.is_empty());
        assert_eq!(table.next_id, u64::MAX);
    }

    #[test]
    fn pair_failure_in_depth_releases_the_color_once_and_returns_the_depth_error() {
        let drops = Rc::new(Cell::new(0));
        let table = RefCell::new(TargetTable::new());
        let released = Cell::new(0);
        let result = create_pair_or_release(
            || {
                let id = table.borrow_mut().insert(Counted(drops.clone())).unwrap();
                Ok(handle(id))
            },
            |_color| Err("depth failed"),
            |color| {
                released.set(released.get() + 1);
                table.borrow_mut().remove(color.__backend_id());
            },
        );
        assert_eq!(result.unwrap_err(), "depth failed");
        assert_eq!(released.get(), 1);
        assert!(table.borrow().map.is_empty());
        assert_eq!(drops.get(), 1);
    }

    #[test]
    fn pair_failure_in_color_calls_neither_depth_nor_release() {
        let called = Cell::new(0);
        let result = create_pair_or_release(
            || Err("color failed"),
            |_color| {
                called.set(called.get() + 1);
                Ok(handle(2))
            },
            |_color| called.set(called.get() + 10),
        );
        assert_eq!(result.unwrap_err(), "color failed");
        assert_eq!(called.get(), 0);
    }

    #[test]
    fn pair_success_returns_both_and_does_not_release() {
        let released = Cell::new(0);
        let (color, depth) = create_pair_or_release::<&str>(
            || Ok(handle(1)),
            |color| {
                assert_eq!(color.__backend_id(), 1);
                Ok(handle(2))
            },
            |_color| released.set(released.get() + 1),
        )
        .unwrap();
        assert_eq!((color.__backend_id(), depth.__backend_id()), (1, 2));
        assert_eq!(released.get(), 0);
    }

    fn facts(id: u64, width: u32, height: u32, depth: Option<DepthConfig>) -> TargetFacts {
        TargetFacts {
            id,
            width,
            height,
            depth,
        }
    }

    fn depth_cfg() -> DepthConfig {
        DepthConfig {
            format: DepthFormat::Depth32Float,
            clear_value: 0.5,
            compare: fandhe_silicon_core::graphics::CompareFunction::Less,
            write_enabled: true,
        }
    }

    fn message(result: Result<(), ContractError>) -> String {
        match result {
            Err(ContractError::InvalidArgument(m)) => m,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    #[test]
    fn resolve_rejects_a_foreign_device_without_looking_up() {
        let calls = Cell::new(0);
        let result = resolve_render_target("op", TargetRole::Color, 2, 1, 7, |_| {
            calls.set(calls.get() + 1);
            None
        });
        assert_eq!(result, Err(ContractError::DeviceMismatch));
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn resolve_names_the_operation_and_role_when_missing() {
        for (role, name) in [(TargetRole::Color, "color"), (TargetRole::Depth, "depth")] {
            let Err(ContractError::InvalidArgument(m)) =
                resolve_render_target("create_x", role, 1, 1, 9, |_| None)
            else {
                panic!("expected InvalidArgument");
            };
            assert!(m.contains("create_x") && m.contains(name), "{m}");
        }
    }

    #[test]
    fn resolve_returns_the_table_value() {
        let found = facts(3, 4, 5, None);
        let got = resolve_render_target("op", TargetRole::Color, 1, 1, 3, |id| {
            assert_eq!(id, 3);
            Some(found.clone())
        });
        assert_eq!(got, Ok(found));
    }

    #[test]
    fn color_target_check_rejects_only_a_depth_target() {
        assert_eq!(check_color_target("op", &facts(1, 2, 2, None)), Ok(()));
        let m = message(check_color_target("op", &facts(1, 2, 2, Some(depth_cfg()))));
        assert!(m.contains("op"));
    }

    #[test]
    fn color_and_depth_check_reports_the_first_cause() {
        let color = facts(1, 8, 8, None);
        let depth = facts(2, 8, 8, Some(depth_cfg()));
        assert_eq!(check_color_and_depth_targets("op", &color, &depth), Ok(()));

        let color_with_depth = facts(1, 8, 8, Some(depth_cfg()));
        let a = message(check_color_and_depth_targets(
            "op",
            &color_with_depth,
            &depth,
        ));
        let b = message(check_color_and_depth_targets("op", &color, &color));
        let same = facts(1, 8, 8, Some(depth_cfg()));
        let c = message(check_color_and_depth_targets("op", &color, &same));
        let wide = facts(2, 9, 8, Some(depth_cfg()));
        let d = message(check_color_and_depth_targets("op", &color, &wide));
        let tall = facts(2, 8, 9, Some(depth_cfg()));
        let e = message(check_color_and_depth_targets("op", &color, &tall));
        let all = [&a, &b, &c, &d, &e];
        for (i, x) in all.iter().enumerate() {
            assert!(x.contains("op"));
            for y in &all[i + 1..] {
                if i != 3 {
                    assert_ne!(x, y);
                }
            }
        }
        assert_eq!(d, e);

        // 色が深度の設定を持ち、同じ id で、大きさも違う組は最初の原因を返す。
        let many = message(check_color_and_depth_targets(
            "op",
            &facts(1, 8, 8, Some(depth_cfg())),
            &facts(1, 9, 9, None),
        ));
        assert_eq!(many, a);
    }

    #[test]
    fn clear_color_widens_each_component() {
        let wide = clear_color_f64(DEFAULT_CLEAR_COLOR);
        for (w, n) in wide.iter().zip(DEFAULT_CLEAR_COLOR) {
            assert_eq!(*w, f64::from(n));
        }
    }
}

/// 描画先の作成の照らしの順（`offscreen_target_request`）と失敗の値（`create_target`）の単体試験（TASK-382 のポインタ）。
/// device に触らない。
#[cfg(all(test, feature = "graphics"))]
mod offscreen_request_tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::checked_target::{CheckedTarget, TargetFormat};
    use super::*;
    use fandhe_silicon_core::graphics::{DepthFormat, PixelFormat};

    const MAX: u32 = 16384;
    const DEPTH: DepthFormat = DepthFormat::Depth32Float;
    const LOST: ContractError = ContractError::DeviceLost { generation: 9 };
    const FORMATS: [(PixelFormat, u64); 3] = [
        (PixelFormat::Rgba8Unorm, 4),
        (PixelFormat::Bgra8Unorm, 4),
        (PixelFormat::Rgba32Float, 16),
    ];

    /// 0 と上限超過の幅・高さ。両方が外れる組も含む。
    const REJECTED: [(u32, u32); 6] = [
        (0, 720),
        (1280, 0),
        (0, 0),
        (MAX + 1, 1),
        (1, MAX + 1),
        (0, MAX + 1),
    ];

    /// `lost_at` 回目（1 から）以後のロストの照らしが `DeviceLost` を返す device で、照らしを流す。
    /// 戻りは、結果と、呼んだ順の記録。駆動は世代 7 を返す。
    fn run<P>(
        lost_at: Option<u32>,
        plan: impl FnOnce() -> Result<P, ContractError>,
    ) -> (Result<(u64, P), ContractError>, Vec<&'static str>) {
        let calls = RefCell::new(Vec::new());
        let checks = Cell::new(0);
        let result = offscreen_target_request(
            || {
                calls.borrow_mut().push("check");
                checks.set(checks.get() + 1);
                match lost_at {
                    Some(at) if checks.get() >= at => Err(LOST),
                    _ => Ok(()),
                }
            },
            || {
                calls.borrow_mut().push("drive");
                7
            },
            || {
                calls.borrow_mut().push("plan");
                plan()
            },
        );
        (result, calls.into_inner())
    }

    #[test]
    fn the_request_checks_drives_checks_again_and_then_plans() {
        let (result, calls) = run(None, || Ok("planned"));
        assert_eq!(result, Ok((7, "planned")));
        assert_eq!(calls, ["check", "drive", "check", "plan"]);
    }

    /// ロスト済みなら、0 と上限超過の入力でも `DeviceLost` で、駆動も計画も呼ばない。
    #[test]
    fn a_lost_device_wins_over_rejected_sizes_without_driving() {
        for (w, h) in REJECTED {
            let (result, calls) = run(Some(1), || {
                CheckedTarget::color((w, h), MAX, PixelFormat::Rgba8Unorm, Ok)
            });
            assert_eq!(result, Err(LOST));
            assert_eq!(calls, ["check"]);
        }
    }

    /// 駆動の間にロストしたら、入力の計画の前に `DeviceLost` を返す。
    #[test]
    fn a_loss_during_the_drive_is_returned_before_the_plan() {
        let (result, calls) = run(Some(2), || {
            CheckedTarget::color((0, 0), MAX, PixelFormat::Rgba8Unorm, Ok)
        });
        assert_eq!(result, Err(LOST));
        assert_eq!(calls, ["check", "drive", "check"]);
    }

    /// 0 と上限超過は、形式と深度の有無によらず `InvalidArgument` で、同じ引数なら同じ値になり、形式の写しは呼ばない。
    #[test]
    fn rejected_sizes_are_invalid_argument_for_every_format() {
        let never = |format: TargetFormat| -> Result<TargetFormat, ContractError> {
            panic!("{format:?} is mapped for a rejected size")
        };
        for (format, _) in FORMATS {
            for size in REJECTED {
                let color = || run(None, || CheckedTarget::color(size, MAX, format, never)).0;
                let pair = || {
                    let plan = || CheckedTarget::color_and_depth(size, MAX, format, DEPTH, never);
                    run(None, plan).0
                };
                assert!(matches!(color(), Err(ContractError::InvalidArgument(_))));
                assert_eq!(color(), color());
                assert!(matches!(pair(), Err(ContractError::InvalidArgument(_))));
                assert_eq!(pair(), pair());
            }
        }
    }

    /// 色だけの口も組の口も、色には色の形式とバイト数、深度には深度の形式とバイト数を組にし、幅と高さを入れ替えない。
    #[test]
    fn each_target_pairs_its_own_format_with_its_own_bytes() {
        let parts = |t: &CheckedTarget<TargetFormat>| {
            (*t.format(), t.width(), t.height(), t.requested_bytes())
        };
        for (format, bytes_per_pixel) in FORMATS {
            for (w, h) in [(1, 1), (1280, 720), (MAX, MAX)] {
                let pixels = u64::from(w) * u64::from(h);
                let expected = (TargetFormat::Color(format), w, h, pixels * bytes_per_pixel);
                let color = CheckedTarget::color((w, h), MAX, format, Ok).expect("color");
                assert_eq!(parts(&color), expected);
                let (color, depth) =
                    CheckedTarget::color_and_depth((w, h), MAX, format, DEPTH, Ok).expect("pair");
                assert_eq!(parts(&color), expected);
                assert_eq!(
                    parts(&depth),
                    (TargetFormat::Depth(DEPTH), w, h, pixels * 4)
                );
            }
        }
    }

    /// 下位に写せない形式は、写しのエラーをそのまま返す。組の口は、色と深度のどちらが写せなくても何も作らない。
    #[test]
    fn a_format_without_a_native_counterpart_is_returned_as_is() {
        let unsupported = || ContractError::Unsupported {
            op: "offscreen_request_tests",
            backend: BackendKind::Metal,
        };
        let (size, color) = ((8, 4), PixelFormat::Rgba32Float);
        let no_color = |format| match format {
            TargetFormat::Color(_) => Err(unsupported()),
            TargetFormat::Depth(_) => Ok(format),
        };
        let no_depth = |format| match format {
            TargetFormat::Color(_) => Ok(format),
            TargetFormat::Depth(_) => Err(unsupported()),
        };
        assert_eq!(
            CheckedTarget::color(size, MAX, color, no_color),
            Err(unsupported())
        );
        assert!(CheckedTarget::color(size, MAX, color, no_depth).is_ok());
        for pair in [
            CheckedTarget::color_and_depth(size, MAX, color, DEPTH, no_color),
            CheckedTarget::color_and_depth(size, MAX, color, DEPTH, no_depth),
        ] {
            assert_eq!(pair, Err(unsupported()));
        }
    }

    /// 作れなかったときの値は、渡されたその描画先のバイト数で、表には入れない。
    #[test]
    fn a_failed_creation_reports_the_bytes_of_its_own_format() {
        let (color, depth) =
            CheckedTarget::color_and_depth((1280, 720), MAX, PixelFormat::Rgba32Float, DEPTH, Ok)
                .expect("pair");
        for (target, requested_bytes) in [(color, 1280 * 720 * 16), (depth, 1280 * 720 * 4)] {
            let inserted = Cell::new(0);
            let result = create_target(
                target.requested_bytes(),
                || None::<()>,
                |()| {
                    inserted.set(inserted.get() + 1);
                    Some(1)
                },
            );
            assert_eq!(
                result,
                Err(ContractError::AllocationFailed { requested_bytes })
            );
            assert_eq!(inserted.get(), 0);
        }
    }

    /// 識別子が尽きたときも同じ値で、作った資源は 1 回だけ落ちる。
    #[test]
    fn an_exhausted_table_reports_the_same_value_and_drops_the_resource_once() {
        let resource = Rc::new(());
        let mut table = TargetTable::new();
        table.next_id = u64::MAX;
        let result = create_target(48, || Some(resource.clone()), |r| table.insert(r));
        assert_eq!(
            result,
            Err(ContractError::AllocationFailed {
                requested_bytes: 48
            })
        );
        assert_eq!(Rc::strong_count(&resource), 1);
        assert!(table.map.is_empty());
    }

    /// 作れたときは、表が払い出した識別子を返し、資源は表に残る。
    #[test]
    fn a_created_resource_is_registered_under_the_returned_id() {
        let mut table = TargetTable::new();
        assert_eq!(create_target(4, || Some('a'), |r| table.insert(r)), Ok(1));
        assert_eq!(create_target(4, || Some('b'), |r| table.insert(r)), Ok(2));
        assert_eq!(table.map.get(&2), Some(&'b'));
    }
}

/// 描画のパイプラインの作成の、下位の呼び出しの前の照らしとエラーの写しの単体試験（TASK-842 のポインタ）。device に触らない。
#[cfg(all(test, feature = "graphics"))]
mod render_pipeline_input_tests {
    use super::*;

    const OP: &str = "create_render_pipeline";

    fn msl(source: &str) -> PipelineInput<'_> {
        PipelineInput::Msl {
            source,
            entry_point: "main_fn",
        }
    }

    fn specialized(constants: &[FunctionConstant]) -> PipelineInput<'_> {
        PipelineInput::MslSpecialized {
            source: "s",
            entry_point: "main_fn",
            function_constants: constants,
        }
    }

    fn bool_constant(index: u32) -> FunctionConstant {
        FunctionConstant {
            index,
            value: FunctionConstantValue::Bool(true),
        }
    }

    /// 受け付ける 4 つの入力は、頂点とフラグメントのどの組でも通る。
    #[test]
    fn every_pair_of_msl_inputs_is_accepted() {
        let constants = [bool_constant(0)];
        let inputs = || {
            [
                msl("s"),
                specialized(&constants),
                PipelineInput::MslWithOptions {
                    source: "s",
                    entry_point: "main_fn",
                    math_mode: MslMathMode::Safe,
                },
                PipelineInput::MslSpecializedWithOptions {
                    source: "s",
                    entry_point: "main_fn",
                    function_constants: &constants,
                    math_mode: MslMathMode::Fast,
                    float_functions: MslFloatFunctions::Precise,
                },
            ]
        };
        for vs in &inputs() {
            for fs in &inputs() {
                assert_eq!(check_render_inputs(OP, vs, fs, &[0, 1]), Ok(()));
            }
        }
    }

    /// ほかの言語の成果物は、段の名前と受け取った variant を載せた `unsupported-input` になる。
    #[test]
    fn other_languages_are_rejected_with_the_stage_and_the_variant() {
        let others = [
            (
                PipelineInput::SpirV {
                    words: &[0],
                    entry_point: "main_fn",
                },
                "SpirV",
            ),
            (
                PipelineInput::CudaC {
                    source: "s",
                    entry_point: "main_fn",
                },
                "CudaC",
            ),
            (
                PipelineInput::Ptx {
                    source: "s",
                    entry_point: "main_fn",
                },
                "Ptx",
            ),
            (
                PipelineInput::Dxil {
                    bytes: &[0],
                    entry_point: "main_fn",
                },
                "Dxil",
            ),
        ];
        let good = msl("s");
        for (input, variant) in &others {
            for (vs, fs, stage) in [(input, &good, "vertex"), (&good, input, "fragment")] {
                let Err(ContractError::ArtifactRejected { kind, reason }) =
                    check_render_inputs(OP, vs, fs, &[0])
                else {
                    panic!("{variant} in the {stage} stage must be rejected");
                };
                assert_eq!(kind, "unsupported-input");
                assert!(
                    reason.starts_with(&format!("{stage} stage: pipeline input {variant} ")),
                    "{reason}"
                );
                assert!(
                    reason.contains(
                        "Msl, MslSpecialized, MslWithOptions and MslSpecializedWithOptions"
                    ),
                    "{reason}"
                );
            }
        }
    }

    /// WGSL は、どちらの段でも、呼ばれた操作の名前を載せた `Unsupported` になる。
    #[test]
    fn wgsl_is_unsupported_with_the_called_operation() {
        let wgsl = PipelineInput::Wgsl {
            source: "s",
            entry_point: "main_fn",
        };
        let good = msl("s");
        for op in [OP, "create_render_pipeline_with_depth"] {
            for (vs, fs) in [(&wgsl, &good), (&good, &wgsl)] {
                assert_eq!(
                    check_render_inputs(op, vs, fs, &[0]),
                    Err(ContractError::Unsupported {
                        op,
                        backend: BackendKind::Metal,
                    })
                );
            }
        }
    }

    /// `slots` の重複と、function constant の番号の重複・範囲外は `InvalidArgument`。定数の文には段の名前が付く。
    #[test]
    fn duplicate_slots_and_bad_constants_are_invalid_arguments() {
        let good = msl("s");
        assert_eq!(
            check_render_inputs(OP, &good, &good, &[0, 1, 0]),
            Err(ContractError::InvalidArgument(
                "duplicate slot in binding layout: 0".into()
            ))
        );
        for constants in [
            vec![bool_constant(3), bool_constant(3)],
            vec![bool_constant(MAX_FUNCTION_CONSTANT_INDEX + 1)],
        ] {
            let bad = specialized(&constants);
            for (vs, fs, stage) in [(&bad, &good, "vertex"), (&good, &bad, "fragment")] {
                let Err(ContractError::InvalidArgument(message)) =
                    check_render_inputs(OP, vs, fs, &[0])
                else {
                    panic!("bad constants in the {stage} stage must be rejected");
                };
                assert!(
                    message.starts_with(&format!("{stage} stage: ")),
                    "{message}"
                );
            }
        }
    }

    /// 入力の言語の拒否は、`slots` と定数の照らしより前に返る。
    #[test]
    fn the_input_language_is_checked_before_slots_and_constants() {
        let constants = [bool_constant(3), bool_constant(3)];
        let ptx = PipelineInput::Ptx {
            source: "s",
            entry_point: "main_fn",
        };
        assert!(matches!(
            check_render_inputs(OP, &specialized(&constants), &ptx, &[0, 0]),
            Err(ContractError::ArtifactRejected {
                kind: "unsupported-input",
                ..
            })
        ));
        assert_eq!(
            check_render_inputs(OP, &specialized(&constants), &msl("s"), &[5, 5]),
            Err(ContractError::InvalidArgument(
                "duplicate slot in binding layout: 5".into()
            ))
        );
    }

    /// 両方の段が悪い入力では、頂点の段のエラーが先に返る。入力の種類と定数のどちらの照らしでも同じ。
    #[test]
    fn the_vertex_stage_error_is_returned_when_both_stages_are_bad() {
        let ptx = PipelineInput::Ptx {
            source: "s",
            entry_point: "main_fn",
        };
        let cuda = PipelineInput::CudaC {
            source: "s",
            entry_point: "main_fn",
        };
        for (vs, fs, variant) in [(&ptx, &cuda, "Ptx"), (&cuda, &ptx, "CudaC")] {
            let Err(ContractError::ArtifactRejected { kind, reason }) =
                check_render_inputs(OP, vs, fs, &[0])
            else {
                panic!("{variant} in the vertex stage must be rejected");
            };
            assert_eq!(kind, "unsupported-input");
            assert!(
                reason.starts_with(&format!("vertex stage: pipeline input {variant} ")),
                "{reason}"
            );
        }

        let duplicate = [bool_constant(3), bool_constant(3)];
        let out_of_range = [bool_constant(MAX_FUNCTION_CONSTANT_INDEX + 1)];
        for (vs, fs) in [
            (&duplicate[..], &out_of_range[..]),
            (&out_of_range, &duplicate),
        ] {
            let expected = prepare_constants(vs).expect_err("bad vertex constants");
            assert_eq!(
                check_render_inputs(OP, &specialized(vs), &specialized(fs), &[0]),
                Err(RenderStage::Vertex.map_error(OP, expected))
            );
        }
    }

    /// compute と分け合う部品の `create_pipeline` の名前は、呼ばれた操作の名前に替わる。値はほかに変えない。
    #[test]
    fn errors_of_the_shared_parts_take_the_operation_and_the_stage() {
        let op = "create_render_pipeline_with_depth";
        assert_eq!(
            RenderStage::Vertex.map_error(
                op,
                ContractError::BackendFailure {
                    op: "create_pipeline",
                    backend: BackendKind::Metal,
                    detail: "function constant index".into(),
                }
            ),
            ContractError::BackendFailure {
                op,
                backend: BackendKind::Metal,
                detail: "vertex stage: function constant index".into(),
            }
        );
        assert_eq!(
            RenderStage::Fragment.map_error(
                op,
                ContractError::ArtifactRejected {
                    kind: "msl",
                    reason: "MSL compilation failed: x".into(),
                }
            ),
            ContractError::ArtifactRejected {
                kind: "msl",
                reason: "fragment stage: MSL compilation failed: x".into(),
            }
        );
        let lost = ContractError::DeviceLost { generation: 7 };
        assert_eq!(RenderStage::Vertex.map_error(op, lost.clone()), lost);
    }

    /// 入口の関数の種類が段と合わないときは、段の名前を載せた `msl` の拒否になる。
    #[test]
    fn a_function_of_another_kind_is_an_msl_rejection() {
        for (stage, reason) in [
            (
                RenderStage::Vertex,
                "vertex stage: entry point is not a vertex function",
            ),
            (
                RenderStage::Fragment,
                "fragment stage: entry point is not a fragment function",
            ),
        ] {
            assert_eq!(
                stage.wrong_function_kind(),
                ContractError::ArtifactRejected {
                    kind: "msl",
                    reason: reason.into(),
                }
            );
        }
    }
}

/// テクスチャの作成の計画（`texture_plan`・`texture_format_floor`）の単体試験。device に触らない。
#[cfg(all(test, feature = "graphics"))]
mod texture_plan_tests {
    use super::*;
    use fandhe_silicon_core::texture::TextureExtent;

    const MAX: u32 = 16384;
    const APPLE9: Option<u8> = Some(9);

    fn desc(
        dimension: TextureDimension,
        width: u32,
        height: u32,
        layers: u32,
        format: TextureFormat,
        usage: TextureUsage,
    ) -> TextureDescriptor<'static> {
        TextureDescriptor::new(
            dimension,
            TextureExtent {
                width,
                height,
                depth_or_array_layers: layers,
            },
            format,
            usage,
        )
    }

    fn unsupported() -> ContractError {
        ContractError::Unsupported {
            op: "create_texture",
            backend: BackendKind::Metal,
        }
    }

    #[test]
    fn dimension_layers_and_samples_select_the_texture_kind() {
        let bind = TextureUsage::TEXTURE_BINDING;
        let rt = TextureUsage::RENDER_ATTACHMENT;
        let f = TextureFormat::Rgba8Unorm;
        let cases = [
            (
                desc(TextureDimension::D1, 64, 1, 1, f, bind),
                TextureKind::D1,
                (64, 1, 1, 1),
            ),
            (
                desc(TextureDimension::D2, 64, 32, 1, f, bind),
                TextureKind::D2,
                (64, 32, 1, 1),
            ),
            (
                desc(TextureDimension::D2, 64, 32, 6, f, bind),
                TextureKind::D2Array,
                (64, 32, 1, 6),
            ),
            (
                desc(TextureDimension::D3, 16, 8, 4, f, bind),
                TextureKind::D3,
                (16, 8, 4, 1),
            ),
        ];
        for (d, kind, (w, h, depth, array)) in cases {
            let plan = texture_plan(&d, MAX, APPLE9).unwrap();
            assert_eq!(plan.kind, kind);
            assert_eq!(
                (plan.width, plan.height, plan.depth, plan.array_length),
                (w, h, depth, array)
            );
            assert_eq!((plan.mip_level_count, plan.sample_count), (1, 1));
        }
        let mut ms = desc(TextureDimension::D2, 64, 32, 1, f, rt);
        ms.sample_count = 4;
        let plan = texture_plan(&ms, MAX, APPLE9).unwrap();
        assert_eq!(plan.kind, TextureKind::D2Multisample);
        assert_eq!(plan.sample_count, 4);
    }

    #[test]
    fn mip_levels_and_bytes_follow_the_descriptor() {
        let mut d = desc(
            TextureDimension::D2,
            256,
            128,
            3,
            TextureFormat::Rgba16Float,
            TextureUsage::TEXTURE_BINDING,
        );
        d.mip_level_count = 9;
        let plan = texture_plan(&d, MAX, APPLE9).unwrap();
        assert_eq!(plan.mip_level_count, 9);
        assert_eq!(plan.requested_bytes, 256 * 128 * 3 * 8);
    }

    #[test]
    fn usages_map_to_the_metal_flags() {
        let f = TextureFormat::Rgba8Unorm;
        let plan = |usage| {
            texture_plan(&desc(TextureDimension::D2, 8, 8, 1, f, usage), MAX, APPLE9)
                .unwrap()
                .usage
        };
        assert_eq!(
            plan(TextureUsage::COPY_SRC | TextureUsage::COPY_DST),
            TextureUsagePlan::default()
        );
        assert_eq!(
            plan(TextureUsage::TEXTURE_BINDING),
            TextureUsagePlan {
                shader_read: true,
                ..TextureUsagePlan::default()
            }
        );
        assert_eq!(
            plan(TextureUsage::STORAGE_BINDING),
            TextureUsagePlan {
                shader_read: true,
                shader_write: true,
                ..TextureUsagePlan::default()
            }
        );
        assert_eq!(
            plan(TextureUsage::RENDER_ATTACHMENT),
            TextureUsagePlan {
                render_target: true,
                ..TextureUsagePlan::default()
            }
        );
        assert_eq!(
            plan(TextureUsage::RENDER_ATTACHMENT | TextureUsage::TRANSIENT_ATTACHMENT),
            TextureUsagePlan {
                render_target: true,
                memoryless: true,
                ..TextureUsagePlan::default()
            }
        );
        let views = [TextureFormat::Rgba8UnormSrgb];
        let mut d = desc(
            TextureDimension::D2,
            8,
            8,
            1,
            f,
            TextureUsage::TEXTURE_BINDING,
        );
        d.view_formats = &views;
        assert!(
            texture_plan(&d, MAX, APPLE9)
                .unwrap()
                .usage
                .pixel_format_view
        );
        let same = [f];
        d.view_formats = &same;
        assert!(
            !texture_plan(&d, MAX, APPLE9)
                .unwrap()
                .usage
                .pixel_format_view
        );
    }

    #[test]
    fn the_common_check_runs_first_with_the_metal_limits() {
        let f = TextureFormat::Rgba8Unorm;
        let bind = TextureUsage::TEXTURE_BINDING;
        let invalid = |d: &TextureDescriptor<'_>| {
            matches!(
                texture_plan(d, MAX, APPLE9),
                Err(ContractError::InvalidArgument(_))
            )
        };
        assert!(invalid(&desc(
            TextureDimension::D2,
            8,
            8,
            1,
            f,
            TextureUsage::empty()
        )));
        assert!(invalid(&desc(TextureDimension::D2, MAX + 1, 8, 1, f, bind)));
        assert!(invalid(&desc(TextureDimension::D1, MAX + 1, 1, 1, f, bind)));
        assert!(invalid(&desc(TextureDimension::D3, 2049, 1, 1, f, bind)));
        assert!(invalid(&desc(TextureDimension::D2, 8, 8, 2049, f, bind)));
        assert!(
            texture_plan(
                &desc(TextureDimension::D2, MAX, MAX, 1, f, bind),
                MAX,
                APPLE9
            )
            .is_ok()
        );
        assert!(
            texture_plan(
                &desc(TextureDimension::D3, 2048, 2048, 2048, f, bind),
                MAX,
                APPLE9
            )
            .is_ok()
        );
        assert!(
            texture_plan(
                &desc(TextureDimension::D2, 8, 8, 2048, f, bind),
                MAX,
                APPLE9
            )
            .is_ok()
        );
        // 作成の検査の値は、Apple の GPU family を捕捉していない device でもそのまま返す。
        assert!(matches!(
            texture_plan(
                &desc(TextureDimension::D2, 8, 8, 1, f, TextureUsage::empty()),
                MAX,
                None
            ),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn descriptors_outside_the_provided_range_are_unsupported() {
        let bind = TextureUsage::TEXTURE_BINDING;
        let rt = TextureUsage::RENDER_ATTACHMENT;
        let d2 = |format, usage| desc(TextureDimension::D2, 8, 8, 1, format, usage);
        let rejected = |d: &TextureDescriptor<'_>, family| {
            assert_eq!(texture_plan(d, MAX, family), Err(unsupported()), "{d:?}");
        };
        rejected(&d2(TextureFormat::Rgba8Unorm, bind), None);
        rejected(&d2(TextureFormat::Bc1RgbaUnorm, bind), APPLE9);
        rejected(&d2(TextureFormat::R16Unorm, bind), APPLE9);
        rejected(&d2(TextureFormat::Depth32FloatStencil8, rt), APPLE9);
        rejected(&d2(TextureFormat::R8Snorm, rt), APPLE9);
        rejected(
            &d2(TextureFormat::Bgra8Unorm, TextureUsage::STORAGE_BINDING),
            APPLE9,
        );
        rejected(
            &d2(
                TextureFormat::R32Uint,
                TextureUsage::STORAGE_BINDING | TextureUsage::STORAGE_ATOMIC,
            ),
            APPLE9,
        );
        let mut ms = d2(TextureFormat::R32Uint, rt);
        ms.sample_count = 4;
        rejected(&ms, APPLE9);
        let mut ms8 = d2(TextureFormat::Rgba8Unorm, rt);
        ms8.sample_count = 8;
        rejected(&ms8, APPLE9);
        let mut ms_array = desc(TextureDimension::D2, 8, 8, 2, TextureFormat::Rgba8Unorm, rt);
        ms_array.sample_count = 4;
        rejected(&ms_array, APPLE9);
    }

    #[test]
    fn every_floor_format_needs_no_feature_and_takes_the_basic_usages() {
        let basic = TextureUsage::COPY_SRC | TextureUsage::COPY_DST | TextureUsage::TEXTURE_BINDING;
        let mut provided = 0;
        for &format in TextureFormat::all() {
            match texture_format_floor(format) {
                Some((usage, _, bytes)) => {
                    provided += 1;
                    assert_eq!(format.required_feature(), None, "{format:?}");
                    assert!(usage.contains(basic), "{format:?}");
                    assert!(!usage.contains(TextureUsage::STORAGE_ATOMIC), "{format:?}");
                    assert!([1, 2, 4, 8, 16].contains(&bytes), "{format:?}");
                }
                None => assert!(format.required_feature().is_some(), "{format:?}"),
            }
        }
        assert_eq!(provided, 42);
    }
}

/// `Bgra8Unorm`・`Rgba32Float` の描画先の作成の前の計画が返すバイト数の試験（TASK-380）。device に触らない。
#[cfg(all(test, feature = "graphics"))]
mod offscreen_format_plan_tests {
    use super::*;
    use fandhe_silicon_core::graphics::PixelFormat;

    #[test]
    fn plan_counts_four_and_sixteen_bytes_per_pixel() {
        for (format, bytes) in [(PixelFormat::Bgra8Unorm, 4), (PixelFormat::Rgba32Float, 16)] {
            assert_eq!(
                offscreen_target_plan(1, 1, 16384, format, None),
                Ok((bytes, None))
            );
            assert_eq!(
                offscreen_target_plan(1280, 720, 16384, format, None),
                Ok((1280 * 720 * bytes, None))
            );
        }
    }
}

/// `Rgba8Unorm` の描画先の作成の前の計画が、いくつかの大きさで返すバイト数の試験（TASK-381）。device に触らない。
#[cfg(all(test, feature = "graphics"))]
mod offscreen_size_plan_tests {
    use super::*;
    use fandhe_silicon_core::graphics::PixelFormat;

    #[test]
    fn plan_counts_four_bytes_per_pixel_for_rgba8unorm_sizes() {
        for (w, h) in [
            (1u32, 1u32),
            (1920, 1080),
            (16384, 1),
            (1, 16384),
            (16384, 16384),
        ] {
            assert_eq!(
                offscreen_target_plan(w, h, 16384, PixelFormat::Rgba8Unorm, None),
                Ok((u64::from(w) * u64::from(h) * 4, None))
            );
        }
        assert_eq!(16384u64 * 16384 * 4, 1 << 30);
    }
}

/// 能力の判定の材料。device を作るときに 1 回だけ GPU family を問い合わせて捕捉し、
/// `query`・`query_ex` は読み直さない。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MetalCapabilitySnapshot {
    /// device が満たす Apple の GPU family の最も高い世代（1〜9）。1 つも満たさないときは `None`。
    apple_family: Option<u8>,
}

/// Apple の GPU family の世代を 9 から 1 へ順に `supports` で問い、最初に真を返した世代を返す。
/// どの世代でも偽なら `None`（Apple の family なし）。真を返した後の世代は問わない。
/// `no_above` が `Some(c)` なら、世代が `c` より高い問いは `supports` を呼ばずに偽と答える。
/// `imp` の `capture_with_no_above` が `supportsFamily` の答えを渡して呼ぶ。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn highest_apple_family(no_above: Option<u8>, mut supports: impl FnMut(u8) -> bool) -> Option<u8> {
    (1..=9).rev().find(|&generation| {
        no_above.is_none_or(|ceiling| generation <= ceiling) && supports(generation)
    })
}

/// family の行が `S2` にならない device で返す値。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotMet {
    /// 表に行の無い機能 ID と同じ値（`UNLISTED_FEATURE_QUERY`）。
    Unlisted,
    /// `Unsupported`（`NotSupported`・`RuntimeApi`）。
    NotSupported,
}

/// Metal の能力の表の行の規則。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MetalRule {
    /// Apple の GPU family の世代が `min` 以上なら `S2`。Apple の family を持ち `min` に届かなければ `below`、
    /// Apple の family を持たなければ `without_apple` の値。捕捉に失敗していれば `S0`。
    AppleFamily {
        min: u8,
        below: NotMet,
        without_apple: NotMet,
    },
    /// `Unsupported`・`NoApi`・根拠なし。捕捉した値を読まない。
    NoApi,
    /// `Unsupported`・`NotSupported`（根拠は `evidence`）。捕捉した値を読まない。
    NotSupported {
        evidence: Option<CapabilityEvidence>,
    },
}

/// Metal の能力の表。行の無い鍵は `UNLISTED_FEATURE_QUERY` になる。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
static METAL_FEATURE_TABLE: [FeatureRow<MetalRule>; 11] = [
    FeatureRow {
        feature: FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
        rule: MetalRule::AppleFamily {
            min: 7,
            below: NotMet::NotSupported,
            without_apple: NotMet::Unlisted,
        },
        source: "Metal Feature Set Tables",
    },
    FeatureRow {
        feature: FEATURE_SHADER_F16,
        rule: MetalRule::AppleFamily {
            min: 1,
            below: NotMet::Unlisted,
            without_apple: NotMet::Unlisted,
        },
        source: "Metal Feature Set Tables",
    },
    FeatureRow {
        feature: FEATURE_SUBGROUP,
        rule: MetalRule::AppleFamily {
            min: 7,
            below: NotMet::Unlisted,
            without_apple: NotMet::Unlisted,
        },
        source: "Metal Feature Set Tables",
    },
    FeatureRow {
        feature: FEATURE_SUBGROUP_BARRIER,
        rule: MetalRule::AppleFamily {
            min: 4,
            below: NotMet::Unlisted,
            without_apple: NotMet::Unlisted,
        },
        source: "Metal Feature Set Tables",
    },
    FeatureRow {
        feature: FEATURE_SHADER_FLOAT32_ATOMIC,
        rule: MetalRule::AppleFamily {
            min: 7,
            below: NotMet::Unlisted,
            without_apple: NotMet::Unlisted,
        },
        source: "Metal Shading Language Specification",
    },
    FeatureRow {
        feature: FEATURE_MAPPABLE_PRIMARY_BUFFERS,
        rule: MetalRule::AppleFamily {
            min: 1,
            below: NotMet::NotSupported,
            without_apple: NotMet::NotSupported,
        },
        source: "Metal Feature Set Tables; MTLDevice.supportsFamily",
    },
    FeatureRow {
        feature: FEATURE_TEXTURE_COMPRESSION_ASTC_HDR,
        rule: MetalRule::AppleFamily {
            min: 6,
            below: NotMet::NotSupported,
            without_apple: NotMet::Unlisted,
        },
        source: "Metal Feature Set Tables",
    },
    FeatureRow {
        feature: FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        rule: MetalRule::NoApi,
        source: "Metal API reference",
    },
    FeatureRow {
        feature: FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32,
        rule: MetalRule::NoApi,
        source: "Metal API reference",
    },
    FeatureRow {
        feature: FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF,
        rule: MetalRule::NoApi,
        source: "Metal API reference",
    },
    FeatureRow {
        feature: FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING,
        rule: MetalRule::NoApi,
        source: "Metal API reference",
    },
];

/// 根拠が実行時の問合せで、`S2` か `Unsupported`（`NotSupported`）の値。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn metal_runtime_decided(supported: bool) -> CapabilityQuery {
    if supported {
        CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    } else {
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: Some(CapabilityEvidence::RuntimeApi),
        }
    }
}

/// `S2` にならない device の値。`metal_evaluate` から呼ばれる。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn not_met(v: NotMet) -> CapabilityQuery {
    match v {
        NotMet::Unlisted => UNLISTED_FEATURE_QUERY,
        NotMet::NotSupported => metal_runtime_decided(false),
    }
}

/// 1 つの行の規則を捕捉した値に当てる。`snapshot` が `None`（捕捉の失敗）なら、family の行は `S0`。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn metal_evaluate(rule: &MetalRule, snapshot: Option<&MetalCapabilitySnapshot>) -> CapabilityQuery {
    match *rule {
        MetalRule::NoApi => CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NoApi),
            evidence: None,
        },
        MetalRule::NotSupported { evidence } => CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence,
        },
        MetalRule::AppleFamily {
            min,
            below,
            without_apple,
        } => match snapshot {
            None => CapabilityQuery {
                level: CapabilityLevel::S0,
                unsupported_reason: None,
                evidence: None,
            },
            Some(s) => match s.apple_family {
                Some(g) if g >= min => metal_runtime_decided(true),
                Some(_) => not_met(below),
                None => not_met(without_apple),
            },
        },
    }
}

/// テクスチャを作る操作の行の鍵（`API_DEVICE_CREATE_TEXTURE`）の、Apple の GPU family を捕捉した device の値。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const CREATE_TEXTURE_QUERY: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::S2,
    unsupported_reason: None,
    evidence: None,
};

/// 作成の鍵の、捕捉に失敗した device の値。作成も捕捉が無ければ拒むので同じ向きになる。
#[cfg(feature = "graphics")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const CREATE_TEXTURE_UNCAPTURED_QUERY: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NotSupported),
    evidence: None,
};

/// 表示先の鍵の表。`METAL_FEATURE_TABLE` に行の無い鍵のときに引く。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
static METAL_SURFACE_TABLE: [FeatureRow<MetalRule>; 1] = [FeatureRow {
    feature: FEATURE_SURFACE,
    rule: MetalRule::NotSupported { evidence: None },
    source: "Metal API reference",
}];

/// 捕捉した値と表から 1 つの機能の値を決める純粋な関数。下位の API を呼ばない。
/// `MetalDevice` の `query`・`query_ex` から呼ばれる。feature `graphics` のビルドでは、テクスチャを作る操作の
/// 行の鍵に、表を引かずに捕捉の値で 3 通りの値（Apple の family あり・family なし・捕捉の失敗）を返す。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn metal_capability_of(
    snapshot: Option<&MetalCapabilitySnapshot>,
    feature: FeatureId,
) -> CapabilityQuery {
    #[cfg(feature = "graphics")]
    if feature == fandhe_silicon_core::capability::API_DEVICE_CREATE_TEXTURE {
        return match snapshot {
            Some(s) if s.apple_family.is_some() => CREATE_TEXTURE_QUERY,
            Some(_) => metal_runtime_decided(false),
            None => CREATE_TEXTURE_UNCAPTURED_QUERY,
        };
    }
    let table: &[FeatureRow<MetalRule>] = if find_row(&METAL_FEATURE_TABLE, feature).is_some() {
        &METAL_FEATURE_TABLE
    } else {
        &METAL_SURFACE_TABLE
    };
    query_from_table(table, feature, |rule| metal_evaluate(rule, snapshot))
}

#[cfg(test)]
mod capability_tests {
    //! 能力の表と純粋な関数の確かめ（TASK-173。どの OS でも流れる）。
    use super::*;
    use fandhe_silicon_core::capability_table::find_row;
    use fandhe_silicon_core::feature_key::{
        FEATURE_EXPERIMENTAL_MESH_SHADER, FEATURE_MULTI_DRAW_INDIRECT_COUNT, FEATURE_QUERY_KEYS,
        FEATURE_TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES,
    };

    fn snap(g: Option<u8>) -> MetalCapabilitySnapshot {
        MetalCapabilitySnapshot { apple_family: g }
    }

    /// 捕捉の値 5 つ: 捕捉の失敗・Apple の family なし・世代 1・6・9。
    fn captures() -> [Option<MetalCapabilitySnapshot>; 5] {
        [
            None,
            Some(snap(None)),
            Some(snap(Some(1))),
            Some(snap(Some(6))),
            Some(snap(Some(9))),
        ]
    }

    /// 捕捉の失敗は `S0` を返し `Unsupported` を返さない（DEV-83）。
    /// 世代・family なしの値は閾値と `not_met` に従い、根拠は `RuntimeApi`（DEV-88）、
    /// `Unsupported` の理由は `NotSupported`（DEV-87）。
    #[test]
    fn family_rows_follow_the_family_and_are_s0_when_not_captured() {
        for row in &METAL_FEATURE_TABLE {
            if let MetalRule::AppleFamily {
                min,
                below,
                without_apple,
            } = row.rule
            {
                let f = row.feature;
                for g in [9, min] {
                    assert_eq!(
                        metal_capability_of(Some(&snap(Some(g))), f),
                        metal_runtime_decided(true)
                    );
                }
                if min > 1 {
                    for g in [min - 1, 1] {
                        assert_eq!(metal_capability_of(Some(&snap(Some(g))), f), not_met(below));
                    }
                }
                assert_eq!(
                    metal_capability_of(Some(&snap(None)), f),
                    not_met(without_apple)
                );
                let q = metal_capability_of(None, f);
                assert_eq!(q.level, CapabilityLevel::S0);
                assert_eq!(q.unsupported_reason, None);
                assert_eq!(q.evidence, None);
            }
        }
    }

    #[test]
    fn no_api_row_returns_no_api() {
        for s in captures() {
            let q = metal_capability_of(s.as_ref(), FEATURE_VULKAN_EXTERNAL_MEMORY_FD);
            assert_eq!(q.level, CapabilityLevel::Unsupported);
            assert_eq!(q.unsupported_reason, Some(UnsupportedReason::NoApi));
            assert_eq!(q.evidence, None);
        }
    }

    #[test]
    fn no_key_returns_s3_or_above() {
        for &key in FEATURE_QUERY_KEYS {
            for s in captures() {
                let q = metal_capability_of(s.as_ref(), key);
                assert!(
                    matches!(
                        q.level,
                        CapabilityLevel::S0 | CapabilityLevel::S2 | CapabilityLevel::Unsupported
                    ),
                    "{key:?} {s:?}"
                );
            }
        }
    }

    #[test]
    fn keys_without_a_row_are_unlisted() {
        for &key in FEATURE_QUERY_KEYS {
            if find_row(&METAL_FEATURE_TABLE, key).is_none() {
                for s in captures() {
                    assert_eq!(
                        metal_capability_of(s.as_ref(), key),
                        UNLISTED_FEATURE_QUERY,
                        "{key:?} {s:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn three_keys_have_no_row() {
        for f in [
            FEATURE_EXPERIMENTAL_MESH_SHADER,
            FEATURE_TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES,
            FEATURE_MULTI_DRAW_INDIRECT_COUNT,
        ] {
            assert!(find_row(&METAL_FEATURE_TABLE, f).is_none(), "{f:?}");
            assert_eq!(
                metal_capability_of(Some(&snap(Some(9))), f),
                UNLISTED_FEATURE_QUERY
            );
        }
    }

    #[test]
    fn surface_key_is_not_supported_without_evidence_for_every_capture() {
        assert!(find_row(&METAL_FEATURE_TABLE, FEATURE_SURFACE).is_none());
        for s in captures() {
            let q = metal_capability_of(s.as_ref(), FEATURE_SURFACE);
            assert_eq!(q.level, CapabilityLevel::Unsupported);
            assert_eq!(q.unsupported_reason, Some(UnsupportedReason::NotSupported));
            assert_eq!(q.evidence, None);
        }
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn surface_key_passes_the_common_checks() {
        use fandhe_silicon_core::capability_rule::check_query;
        for s in captures() {
            check_query(
                FEATURE_SURFACE,
                metal_capability_of(s.as_ref(), FEATURE_SURFACE),
            )
            .unwrap_or_else(|e| panic!("{s:?}: {e:?}"));
        }
    }

    #[cfg(feature = "test-support")]
    #[test]
    fn table_passes_the_common_checks() {
        use fandhe_silicon_core::capability_rule::check_query;
        for &key in FEATURE_QUERY_KEYS {
            for g in [None, Some(None), Some(Some(1)), Some(Some(9))] {
                let s = g.map(snap);
                check_query(key, metal_capability_of(s.as_ref(), key))
                    .unwrap_or_else(|e| panic!("{key:?} {g:?}: {e:?}"));
            }
        }
    }
}

#[cfg(test)]
mod family_answer_tests {
    //! GPU family の問いの答えと能力の表の値の確かめ（TASK-185。どの OS でも流れる）。
    use super::*;

    /// `S2`・理由なし・`RuntimeApi`。
    const YES: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S2,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };
    /// `Unsupported`・`NotSupported`・`RuntimeApi`。
    const NO: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NotSupported),
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };
    /// 表に行の無い鍵と同じ値。
    const UNL: CapabilityQuery = UNLISTED_FEATURE_QUERY;

    /// family の 7 行の値。添字は `NO` と答えない世代の上限 `c`（0〜9。0 はどの世代も `NO`）。
    pub(super) const EXPECTED: [(FeatureId, [CapabilityQuery; 10]); 7] = [
        (
            FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
            [UNL, NO, NO, NO, NO, NO, NO, YES, YES, YES],
        ),
        (
            FEATURE_SHADER_F16,
            [UNL, YES, YES, YES, YES, YES, YES, YES, YES, YES],
        ),
        (
            FEATURE_SUBGROUP,
            [UNL, UNL, UNL, UNL, UNL, UNL, UNL, YES, YES, YES],
        ),
        (
            FEATURE_SUBGROUP_BARRIER,
            [UNL, UNL, UNL, UNL, YES, YES, YES, YES, YES, YES],
        ),
        (
            FEATURE_SHADER_FLOAT32_ATOMIC,
            [UNL, UNL, UNL, UNL, UNL, UNL, UNL, YES, YES, YES],
        ),
        (
            FEATURE_MAPPABLE_PRIMARY_BUFFERS,
            [NO, YES, YES, YES, YES, YES, YES, YES, YES, YES],
        ),
        (
            FEATURE_TEXTURE_COMPRESSION_ASTC_HDR,
            [UNL, NO, NO, NO, NO, NO, YES, YES, YES, YES],
        ),
    ];

    /// 9 から 1 へ順に問い、最初に真を返した世代で止まる。どれも偽なら `None`。
    /// 上限より高い世代では `supports` を呼ばない。
    #[test]
    fn the_first_yes_is_captured_and_no_call_is_made_above_the_ceiling() {
        /// (上限, 真を返す世代の上限, 捕捉する世代, `supports` を呼んだ世代の並び)
        type Case = (Option<u8>, u8, Option<u8>, &'static [u8]);
        let cases: [Case; 7] = [
            (None, 9, Some(9), &[9]),
            (None, 6, Some(6), &[9, 8, 7, 6]),
            (None, 0, None, &[9, 8, 7, 6, 5, 4, 3, 2, 1]),
            (Some(9), 9, Some(9), &[9]),
            (Some(6), 9, Some(6), &[6]),
            (Some(6), 4, Some(4), &[6, 5, 4]),
            (Some(0), 9, None, &[]),
        ];
        for (no_above, yes_up_to, captured, called) in cases {
            let mut calls = Vec::new();
            let got = highest_apple_family(no_above, |generation| {
                calls.push(generation);
                generation <= yes_up_to
            });
            assert_eq!(got, captured, "{no_above:?} {yes_up_to}");
            assert_eq!(calls, called, "{no_above:?} {yes_up_to}");
        }
    }

    // DEV-98
    /// 世代が `c` より高い問いに `NO` と答えた捕捉では、family の 7 行が表の値どおりで、
    /// どれも `S0` でない（捕捉の失敗の `S0` とは別）。`NoApi` の行は変わらない。
    #[test]
    fn a_no_above_the_ceiling_gives_the_table_value_and_not_s0() {
        for ceiling in 0..=9u8 {
            let snapshot = MetalCapabilitySnapshot {
                apple_family: highest_apple_family(Some(ceiling), |_| true),
            };
            for (feature, values) in EXPECTED {
                let got = metal_capability_of(Some(&snapshot), feature);
                assert_eq!(got, values[usize::from(ceiling)], "{feature:?} {ceiling}");
                assert_ne!(got.level, CapabilityLevel::S0, "{feature:?} {ceiling}");
            }
            assert_eq!(
                metal_capability_of(Some(&snapshot), FEATURE_VULKAN_EXTERNAL_MEMORY_FD),
                CapabilityQuery {
                    level: CapabilityLevel::Unsupported,
                    unsupported_reason: Some(UnsupportedReason::NoApi),
                    evidence: None,
                }
            );
        }
    }

    /// 表の family の行と `EXPECTED` の鍵が 1 対 1 で、同じ並び。
    #[test]
    fn expected_names_every_family_row_once() {
        let family_rows: Vec<FeatureId> = METAL_FEATURE_TABLE
            .iter()
            .filter(|row| matches!(row.rule, MetalRule::AppleFamily { .. }))
            .map(|row| row.feature)
            .collect();
        let expected: Vec<FeatureId> = EXPECTED.iter().map(|(feature, _)| *feature).collect();
        assert_eq!(family_rows, expected);
    }
}

/// Vulkan 専用の 4 機能の行の試験（TASK-1226。どの OS でも流れる）。
#[cfg(test)]
mod vulkan_only_feature_tests {
    use super::*;
    use fandhe_silicon_core::capability::KeyList;

    const VULKAN_ONLY_KEYS: [FeatureId; 4] = [
        FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32,
        FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF,
        FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING,
    ];

    /// 4 つの鍵の期待の値。`imp` の device の要る試験も使う。
    pub(super) const EXPECTED: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NoApi),
        evidence: None,
    };

    /// 捕捉の値 11 個: 捕捉の失敗・Apple の family なし・世代 1〜9。
    fn captures() -> Vec<Option<MetalCapabilitySnapshot>> {
        let mut all = vec![None, Some(MetalCapabilitySnapshot { apple_family: None })];
        all.extend((1..=9).map(|g| {
            Some(MetalCapabilitySnapshot {
                apple_family: Some(g),
            })
        }));
        all
    }

    /// `NoApi` の規則の行は、4 つの鍵に 1 つずつで、ほかの鍵に無い。
    #[test]
    fn the_no_api_rows_are_the_four_keys() {
        let rows: Vec<FeatureId> = METAL_FEATURE_TABLE
            .iter()
            .filter(|row| row.rule == MetalRule::NoApi)
            .map(|row| row.feature)
            .collect();
        assert_eq!(rows, VULKAN_ONLY_KEYS);
        for key in VULKAN_ONLY_KEYS {
            let count = METAL_FEATURE_TABLE
                .iter()
                .filter(|row| row.feature == key)
                .count();
            assert_eq!(count, 1, "{key:?}");
        }
    }

    /// 4 つの鍵は、捕捉の失敗を含むどの捕捉の値でも `Unsupported`・`NoApi`・根拠なしを返す。
    #[test]
    fn the_four_keys_are_no_api_without_evidence_for_every_capture() {
        for key in VULKAN_ONLY_KEYS {
            for s in captures() {
                assert_eq!(
                    metal_capability_of(s.as_ref(), key),
                    EXPECTED,
                    "{key:?} {s:?}"
                );
            }
        }
    }

    /// 4 つの鍵の一覧の中で、`NoApi` を返す鍵は Vulkan 専用の 4 つだけ。
    #[test]
    fn only_the_four_keys_are_no_api_for_every_capture() {
        for s in captures() {
            let mut no_api = Vec::new();
            for list in [
                KeyList::Features,
                KeyList::Downlevel,
                KeyList::Limits,
                KeyList::TextureFormats,
            ] {
                for &key in list.keys() {
                    let q = metal_capability_of(s.as_ref(), key);
                    if q.unsupported_reason == Some(UnsupportedReason::NoApi) {
                        no_api.push(key);
                    }
                }
            }
            assert_eq!(no_api.len(), VULKAN_ONLY_KEYS.len(), "{s:?} {no_api:?}");
            for key in VULKAN_ONLY_KEYS {
                assert!(no_api.contains(&key), "{key:?} {s:?}");
            }
        }
    }
}

/// テクスチャとサンプラーを作る操作の行の 2 つの鍵の値の試験（TASK-385。どの OS でも流れる）。
#[cfg(test)]
mod create_key_tests {
    use super::*;
    use fandhe_silicon_core::capability::{API_DEVICE_CREATE_SAMPLER, API_DEVICE_CREATE_TEXTURE};

    /// 捕捉の値 5 つ: 捕捉の失敗・Apple の family なし・世代 1・6・9。
    fn captures() -> [Option<MetalCapabilitySnapshot>; 5] {
        let snap = |g| Some(MetalCapabilitySnapshot { apple_family: g });
        [
            None,
            snap(None),
            snap(Some(1)),
            snap(Some(6)),
            snap(Some(9)),
        ]
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn create_texture_key_is_s2_when_an_apple_family_is_captured() {
        for g in [1, 6, 9] {
            let s = Some(MetalCapabilitySnapshot {
                apple_family: Some(g),
            });
            assert_eq!(
                metal_capability_of(s.as_ref(), API_DEVICE_CREATE_TEXTURE),
                CapabilityQuery {
                    level: CapabilityLevel::S2,
                    unsupported_reason: None,
                    evidence: None,
                },
                "{s:?}"
            );
        }
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn create_texture_key_is_unsupported_when_no_apple_family_is_captured() {
        let s = Some(MetalCapabilitySnapshot { apple_family: None });
        assert_eq!(
            metal_capability_of(s.as_ref(), API_DEVICE_CREATE_TEXTURE),
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NotSupported),
                evidence: Some(CapabilityEvidence::RuntimeApi),
            }
        );
    }

    #[cfg(feature = "graphics")]
    #[test]
    fn create_texture_key_is_unsupported_without_evidence_when_the_capture_failed() {
        assert_eq!(
            metal_capability_of(None, API_DEVICE_CREATE_TEXTURE),
            CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NotSupported),
                evidence: None,
            }
        );
    }

    #[cfg(not(feature = "graphics"))]
    #[test]
    fn create_texture_key_has_no_row_without_graphics() {
        for s in captures() {
            assert_eq!(
                metal_capability_of(s.as_ref(), API_DEVICE_CREATE_TEXTURE),
                UNLISTED_FEATURE_QUERY,
                "{s:?}"
            );
        }
    }

    #[test]
    fn create_sampler_key_has_no_row() {
        for s in captures() {
            assert_eq!(
                metal_capability_of(s.as_ref(), API_DEVICE_CREATE_SAMPLER),
                UNLISTED_FEATURE_QUERY,
                "{s:?}"
            );
        }
    }
}

/// 問合せの組の使えるかの捕捉が下位に問う 4 つ。実物は `MetalQueryProbe`、試験は偽の値を使う。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
trait QuerySetProbe {
    /// timestamp の counter set の値。
    type CounterSet;
    /// 段の境界での標本の取得に対応するか。
    fn supports_stage_boundary_sampling(&self) -> bool;
    /// 名前が timestamp の counter set。無ければ `None`。
    fn timestamp_counter_set(&self) -> Option<Self::CounterSet>;
    /// 周波数の口を持つ OS か。
    fn responds_to_timestamp_frequency(&self) -> bool;
    /// 周波数（刻み / 秒）。`responds_to_timestamp_frequency` が真のときだけ呼ぶ。
    fn timestamp_frequency(&self) -> u64;
}

/// `MetalDevice::new` が 1 回だけ捕捉する、問合せの組の使えるかと刻みの周期。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq)]
struct QuerySetSupport {
    /// 段の境界での標本の取得に対応する。
    stage_boundary: bool,
    /// timestamp の counter set がある。
    timestamp_set: bool,
    /// 刻み 1 つのナノ秒。周波数の口が無い・周波数が 0 なら `None`。
    period: Option<f64>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl QuerySetSupport {
    /// `Timestamp` の組を作れるか。
    fn usable(&self) -> bool {
        self.stage_boundary && self.timestamp_set
    }
}

/// 周波数（刻み / 秒）から刻み 1 つのナノ秒を求める。0 は `None`。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn period_from_frequency(frequency: u64) -> Option<f64> {
    (frequency > 0).then(|| 1e9 / frequency as f64)
}

/// 下位に問い、捕捉の値と timestamp の counter set を返す。周波数は、口がある OS でだけ読む。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn capture_query_support<P: QuerySetProbe>(probe: &P) -> (QuerySetSupport, Option<P::CounterSet>) {
    let counter_set = probe.timestamp_counter_set();
    let period = if probe.responds_to_timestamp_frequency() {
        period_from_frequency(probe.timestamp_frequency())
    } else {
        None
    };
    let support = QuerySetSupport {
        stage_boundary: probe.supports_stage_boundary_sampling(),
        timestamp_set: counter_set.is_some(),
        period,
    };
    (support, counter_set)
}

/// `timestamp_period` の値。使えない device・周期が分からない device は `Unsupported`（0 は返さない）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn query_period(support: &QuerySetSupport) -> Result<f64, ContractError> {
    match support.period {
        Some(period) if support.usable() => Ok(period),
        _ => Err(ContractError::Unsupported {
            op: "timestamp_period",
            backend: BackendKind::Metal,
        }),
    }
}

/// 標本の入れ物の作成の失敗の種類。下位のエラーの番号を写す。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SampleBufferFailure {
    OutOfMemory,
    Invalid,
    Internal,
    Other,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl SampleBufferFailure {
    /// `MTLCounterSampleBufferError` の番号から種類を求める。
    fn from_code(code: isize) -> Self {
        match code {
            0 => Self::OutOfMemory,
            1 => Self::Invalid,
            2 => Self::Internal,
            _ => Self::Other,
        }
    }

    /// `create_query_set` の `BackendFailure` にする。説明は固定の文と種類の名前だけ。
    fn into_error(self) -> ContractError {
        let kind = match self {
            Self::OutOfMemory => "out of memory",
            Self::Invalid => "invalid",
            Self::Internal => "internal",
            Self::Other => "other",
        };
        ContractError::BackendFailure {
            op: "create_query_set",
            backend: BackendKind::Metal,
            detail: format!("counter sample buffer creation failed: {kind}"),
        }
    }
}

/// 問合せの組の表の 1 項目。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct QuerySetEntry<S> {
    /// 標本の入れ物。
    sample_buffer: S,
    /// 払い出したときの世代。
    generation: u64,
    /// この組を使っている投入。
    in_flight: InFlightUses,
}

/// 問合せの組の表。識別子を 1 から払い出して再利用せず、使用中に破棄された組は手放しを遅らせる。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct QuerySetTable<S> {
    next_id: u64,
    map: HashMap<u64, QuerySetEntry<S>>,
    pending: PendingReleases<S>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl<S> QuerySetTable<S> {
    fn new() -> Self {
        Self {
            next_id: 1,
            map: HashMap::new(),
            pending: PendingReleases::new(),
        }
    }

    /// 項目を入れて識別子を返す。尽きたときは表を変えず、渡した項目を返す。
    fn try_insert(&mut self, entry: QuerySetEntry<S>) -> Result<u64, QuerySetEntry<S>> {
        let id = self.next_id;
        match id.checked_add(1) {
            Some(next) => self.next_id = next,
            None => return Err(entry),
        }
        self.map.insert(id, entry);
        Ok(id)
    }

    /// 識別子と世代が合う項目を外す。使用中なら手放しを遅らせて `None`、そうでなければ標本の入れ物を返す。
    /// 返した入れ物は、呼び出し側が錠の外で落とす。
    fn destroy(
        &mut self,
        id: u64,
        generation: u64,
        in_use: impl Fn(&InFlightUses) -> bool,
    ) -> Option<S> {
        let entry = remove_issued(&mut self.map, id, generation, |e| e.generation)?;
        if in_use(&entry.in_flight) {
            self.pending.push(entry.in_flight, entry.sample_buffer);
            None
        } else {
            Some(entry.sample_buffer)
        }
    }

    /// 使った投入が全部終わった、遅らせていた入れ物を外して返す。
    fn take_finished(&mut self, is_finished: impl Fn(u64) -> bool) -> Vec<S> {
        self.pending.take_finished(is_finished)
    }
}

/// `create_query_set` の照らす順。下位を呼ぶのは、ロスト・個数・種類・捕捉を通った後の `create` だけ。
///
/// - エラー: ロスト `DeviceLost`・個数 `InvalidArgument`・`Timestamp` 以外と非対応 `Unsupported`・
///   識別子の枯渇 `AllocationFailed`（作った入れ物は落とす）
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn create_query_set_with<S>(
    desc: &QuerySetDescriptor<'_>,
    ensure_not_lost: impl FnOnce() -> Result<(), ContractError>,
    support: &QuerySetSupport,
    create: impl FnOnce(Option<&str>, u32) -> Result<S, ContractError>,
    register: impl FnOnce(S) -> Result<u64, S>,
) -> Result<u64, ContractError> {
    ensure_not_lost()?;
    validate_query_set_count(desc.count)?;
    let unsupported = || ContractError::Unsupported {
        op: "create_query_set",
        backend: BackendKind::Metal,
    };
    if desc.ty != QueryType::Timestamp || !support.usable() {
        return Err(unsupported());
    }
    let sample_buffer = create(desc.label, desc.count)?;
    register(sample_buffer).map_err(|rejected| {
        drop(rejected);
        ContractError::AllocationFailed {
            requested_bytes: u64::from(desc.count).saturating_mul(QUERY_SIZE),
        }
    })
}
#[cfg(test)]
mod query_set_tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    /// 呼ばれた回数を数える偽の下位。
    struct FakeProbe {
        stage: bool,
        set: bool,
        responds: bool,
        frequency: u64,
        frequency_calls: Cell<u32>,
    }

    impl FakeProbe {
        fn new(stage: bool, set: bool, responds: bool, frequency: u64) -> Self {
            Self {
                stage,
                set,
                responds,
                frequency,
                frequency_calls: Cell::new(0),
            }
        }
    }

    impl QuerySetProbe for FakeProbe {
        type CounterSet = ();
        fn supports_stage_boundary_sampling(&self) -> bool {
            self.stage
        }
        fn timestamp_counter_set(&self) -> Option<()> {
            self.set.then_some(())
        }
        fn responds_to_timestamp_frequency(&self) -> bool {
            self.responds
        }
        fn timestamp_frequency(&self) -> u64 {
            self.frequency_calls.set(self.frequency_calls.get() + 1);
            self.frequency
        }
    }

    fn usable() -> QuerySetSupport {
        capture_query_support(&FakeProbe::new(true, true, true, 24_000_000)).0
    }

    fn desc(ty: QueryType, count: u32) -> QuerySetDescriptor<'static> {
        QuerySetDescriptor::new(ty, count)
    }

    /// 作成の流れを、`create` の呼び出し回数つきで流す。
    fn run(
        d: &QuerySetDescriptor<'_>,
        lost: bool,
        support: &QuerySetSupport,
        table: &mut QuerySetTable<Rc<()>>,
        created: &Cell<u32>,
    ) -> Result<u64, ContractError> {
        create_query_set_with(
            d,
            || lost_result(lost, 3),
            support,
            |_, _| {
                created.set(created.get() + 1);
                Ok(Rc::new(()))
            },
            |sample_buffer| {
                table
                    .try_insert(QuerySetEntry {
                        sample_buffer,
                        generation: 3,
                        in_flight: InFlightUses::default(),
                    })
                    .map_err(|e| e.sample_buffer)
            },
        )
    }

    fn unsupported(op: &'static str) -> ContractError {
        ContractError::Unsupported {
            op,
            backend: BackendKind::Metal,
        }
    }

    #[test]
    fn capture_covers_four_cases() {
        let (s, set) = capture_query_support(&FakeProbe::new(false, true, true, 1));
        assert!(!s.usable() && set.is_some());
        let (s, set) = capture_query_support(&FakeProbe::new(true, false, true, 1));
        assert!(!s.usable() && set.is_none());
        let (s, _) = capture_query_support(&FakeProbe::new(true, true, true, 1));
        assert!(s.usable());
        let probe = FakeProbe::new(true, true, false, 1);
        let (s, _) = capture_query_support(&probe);
        assert!(s.usable());
        assert_eq!(probe.frequency_calls.get(), 0);
        assert_eq!(query_period(&s), Err(unsupported("timestamp_period")));
    }

    #[test]
    fn unusable_support_rejects_create_and_period() {
        for (stage, set) in [(false, true), (true, false)] {
            let (s, _) = capture_query_support(&FakeProbe::new(stage, set, true, 24_000_000));
            let created = Cell::new(0);
            let mut table = QuerySetTable::new();
            let d = desc(QueryType::Timestamp, 4);
            assert_eq!(
                run(&d, false, &s, &mut table, &created),
                Err(unsupported("create_query_set"))
            );
            assert_eq!(created.get(), 0);
            assert_eq!(query_period(&s), Err(unsupported("timestamp_period")));
        }
    }

    #[test]
    fn period_is_the_inverse_of_the_frequency() {
        let (s, _) = capture_query_support(&FakeProbe::new(true, true, true, 0));
        assert_eq!(query_period(&s), Err(unsupported("timestamp_period")));
        assert_eq!(period_from_frequency(0), None);
        let s = usable();
        let first = query_period(&s).unwrap();
        assert_eq!(first, 1e9 / 24_000_000_f64);
        assert_eq!(query_period(&s).unwrap(), first);
    }

    #[test]
    fn out_of_range_inputs_do_not_call_the_lower_layer() {
        let created = Cell::new(0);
        let mut table = QuerySetTable::new();
        for ty in [QueryType::Occlusion, QueryType::PipelineStatistics] {
            assert_eq!(
                run(&desc(ty, 4), false, &usable(), &mut table, &created),
                Err(unsupported("create_query_set"))
            );
        }
        assert_eq!(
            run(
                &desc(QueryType::Timestamp, 4),
                true,
                &usable(),
                &mut table,
                &created
            ),
            Err(ContractError::DeviceLost { generation: 3 })
        );
        assert_eq!(created.get(), 0);
        assert!(table.map.is_empty());
    }

    #[test]
    fn count_bounds_are_checked_before_the_type() {
        let created = Cell::new(0);
        let mut table = QuerySetTable::new();
        for count in [0, 4097] {
            let r = run(
                &desc(QueryType::Occlusion, count),
                false,
                &usable(),
                &mut table,
                &created,
            );
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
        }
        assert_eq!(created.get(), 0);
        for count in [1, 4096] {
            let r = run(
                &desc(QueryType::Timestamp, count),
                false,
                &usable(),
                &mut table,
                &created,
            );
            assert!(r.is_ok());
        }
        assert_eq!(created.get(), 2);
    }

    #[test]
    fn ids_start_at_one_and_are_not_reused() {
        let created = Cell::new(0);
        let mut table = QuerySetTable::new();
        let d = desc(QueryType::Timestamp, 2);
        let a = run(&d, false, &usable(), &mut table, &created).unwrap();
        assert_eq!(a, 1);
        assert!(table.destroy(a, 3, |_| false).is_some());
        let b = run(&d, false, &usable(), &mut table, &created).unwrap();
        assert_eq!(b, 2);
    }

    #[test]
    fn exhausted_ids_fail_and_drop_the_new_sample_buffer() {
        let created = Cell::new(0);
        let mut table: QuerySetTable<Rc<()>> = QuerySetTable::new();
        table.next_id = u64::MAX;
        let witness = Rc::new(());
        let w = witness.clone();
        let r = create_query_set_with(
            &desc(QueryType::Timestamp, 5),
            || Ok(()),
            &usable(),
            |_, _| {
                created.set(created.get() + 1);
                Ok(w)
            },
            |sample_buffer| {
                table
                    .try_insert(QuerySetEntry {
                        sample_buffer,
                        generation: 3,
                        in_flight: InFlightUses::default(),
                    })
                    .map_err(|e| e.sample_buffer)
            },
        );
        assert_eq!(
            r,
            Err(ContractError::AllocationFailed {
                requested_bytes: 5 * QUERY_SIZE
            })
        );
        assert_eq!(Rc::strong_count(&witness), 1);
        assert!(table.map.is_empty());
        assert_eq!(table.next_id, u64::MAX);
    }

    #[test]
    fn creation_failure_maps_to_a_fixed_backend_failure_and_leaves_no_entry() {
        let mut table: QuerySetTable<Rc<()>> = QuerySetTable::new();
        let r = create_query_set_with(
            &desc(QueryType::Timestamp, 2),
            || Ok(()),
            &usable(),
            |_, _| -> Result<Rc<()>, ContractError> {
                Err(SampleBufferFailure::from_code(1).into_error())
            },
            |_: Rc<()>| unreachable!("register is not reached"),
        );
        assert_eq!(
            r,
            Err(ContractError::BackendFailure {
                op: "create_query_set",
                backend: BackendKind::Metal,
                detail: "counter sample buffer creation failed: invalid".into(),
            })
        );
        assert!(table.map.is_empty());
        assert_eq!(table.next_id, 1);
        table.next_id = 1;
        assert_eq!(
            SampleBufferFailure::from_code(0),
            SampleBufferFailure::OutOfMemory
        );
        assert_eq!(
            SampleBufferFailure::from_code(2),
            SampleBufferFailure::Internal
        );
        assert_eq!(
            SampleBufferFailure::from_code(99),
            SampleBufferFailure::Other
        );
    }

    #[test]
    fn destroy_ignores_unknown_and_stale_handles() {
        let created = Cell::new(0);
        let mut table = QuerySetTable::new();
        let id = run(
            &desc(QueryType::Timestamp, 2),
            false,
            &usable(),
            &mut table,
            &created,
        )
        .unwrap();
        assert!(table.destroy(id + 7, 3, |_| false).is_none());
        assert!(table.destroy(id, 4, |_| false).is_none());
        assert_eq!(table.map.len(), 1);
        assert!(table.destroy(id, 3, |_| false).is_some());
        assert!(table.map.is_empty());
    }

    #[test]
    fn destroy_delays_release_while_an_unfinished_submission_uses_the_set() {
        let mut table: QuerySetTable<Rc<()>> = QuerySetTable::new();
        let witness = Rc::new(());
        let mut uses = InFlightUses::default();
        uses.add(9, |_| false);
        let id = table
            .try_insert(QuerySetEntry {
                sample_buffer: witness.clone(),
                generation: 3,
                in_flight: uses,
            })
            .unwrap_or_else(|_| unreachable!());
        let kept = table.destroy(id, 3, |u| u.in_use(|_| false));
        assert!(kept.is_none());
        assert!(table.map.is_empty());
        assert_eq!(Rc::strong_count(&witness), 2);
        assert!(table.take_finished(|_| false).is_empty());
        assert_eq!(Rc::strong_count(&witness), 2);
        let finished = table.take_finished(|_| true);
        assert_eq!(finished.len(), 1);
        drop(finished);
        assert_eq!(Rc::strong_count(&witness), 1);
    }
}
#[cfg(target_os = "macos")]
mod imp {
    use std::cell::Cell;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard};

    use super::accept_compute_request;
    use super::check_requirements;
    #[cfg(feature = "graphics")]
    use super::merge_requirements;
    #[cfg(feature = "native-blocking-wait")]
    use super::span_of;
    use super::sweep_stale_table;
    #[cfg(feature = "native-blocking-wait")]
    use super::unissued_wait_error;
    #[cfg(feature = "native-blocking-wait")]
    use super::wait_result;
    use super::{BindingArg, ConstantArg, DispatchArgs, ThreadgroupArg};
    use super::{
        BufState, Callback, CompilePlan, ConstantKind, DispatchRecord, EncoderRecord, GroupState,
        OpenEncoders, PendingReleases, PipelineReflection, RecordSegment, RecordedBinding,
        RecordedBuffer, ReflectedDataType, SizePool, Submissions, TransferEntry, TransferOperand,
        TransferRecord, check_clear_record, check_copy_record, check_declared_operands,
        check_dispatch_args, check_handle_record, check_recorded_buffers, check_recorded_transfers,
        check_token_owner, check_unique_slots, classify_pipeline_input, classify_reflected_buffer,
        compile_plan, drive_table_with, driven_generation, encode_plan, finish_all, group_state_of,
        missing_required_constants, missing_required_reason, observe_buffer, precheck_submit,
        precheck_submit_many, prepare_constants, register_table, remove_issued, retire,
        split_record_segments, take_next,
    };
    #[cfg(feature = "graphics")]
    use super::{
        DEFAULT_CLEAR_COLOR, TargetFacts, TargetRole, TargetTable, check_color_and_depth_targets,
        check_color_target,
        checked_target::{CheckedTarget, TargetFormat},
        clear_color_f64, create_pair_or_release, create_target, offscreen_target_request,
        resolve_render_target,
    };
    use super::{
        DISPATCH_EXECUTION_ENABLED, MAX_FUNCTION_CONSTANT_INDEX, cache_key_version, host_range,
        metal_cache_key, usage_access_range,
    };
    use super::{InFlightUses, touched_buffer_ids};
    use super::{MetalCapabilitySnapshot, highest_apple_family, metal_capability_of};
    use super::{
        QuerySetEntry, QuerySetProbe, QuerySetSupport, QuerySetTable, SampleBufferFailure,
        capture_query_support, create_query_set_with, query_period,
    };
    #[cfg(feature = "graphics")]
    use super::{RenderStage, check_render_inputs};
    #[cfg(feature = "graphics")]
    use super::{TextureKind, TexturePlan, texture_plan};
    use super::{destroy_in_order, run_callbacks};
    use fandhe_silicon_core::capability_requirement::Requirement;
    #[cfg(feature = "graphics")]
    use fandhe_silicon_core::execution::ConstantBinding;
    #[cfg(feature = "graphics")]
    use fandhe_silicon_core::graphics::{
        CompareFunction, DepthConfig, DepthFormat, GraphicsOps, IndexFormat, PixelFormat,
        RenderEncoder, ScissorRect, Viewport,
    };
    #[cfg(feature = "graphics")]
    use fandhe_silicon_core::render_target::RenderTargetHandle;
    #[cfg(feature = "graphics")]
    use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
    #[cfg(feature = "graphics")]
    use fandhe_silicon_core::texture::{TextureDescriptor, TextureHandle, TextureOps, TextureView};
    #[cfg(feature = "graphics")]
    use fandhe_silicon_core::texture_format::TextureFormat;

    #[cfg(feature = "artifact-inspection")]
    use super::{ARTIFACT_READ_LIMIT, artifact_path_str, read_written_artifact};
    #[cfg(feature = "artifact-inspection")]
    use fandhe_silicon_core::artifact::ArtifactHooks;
    use fandhe_silicon_core::capability::{
        BackendKind, Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
    };
    use fandhe_silicon_core::device::{
        __backend_next_device_id, Device, DeviceDiagnostics, DeviceOwnership, DeviceProvider,
        DeviceRequest, Profile,
    };
    #[cfg(feature = "fault-injection")]
    use fandhe_silicon_core::device_lost::{DeviceLostNotify, LostCallback};
    use fandhe_silicon_core::error::DeviceLostReason;
    use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError};
    use fandhe_silicon_core::execution::{
        __BackendSharedEncoderCloser, __backend_next_encoder_id, BindingLayout, CacheKey,
        CommandEncoder, CommandQueue, ComputeOps, GpuTiming, ImportedSemaphoreHandle,
        OperandBinding, OperandConstant, OperandSpec, PipelineHandle, PipelineInput, SubmitToken,
    };
    #[cfg(feature = "artifact-inspection")]
    use fandhe_silicon_core::execution::{MslMathMode, validate_declared_operands};
    #[cfg(feature = "fault-injection")]
    use fandhe_silicon_core::fault::FaultHooks;
    use fandhe_silicon_core::memory::{
        BufferHandle, BufferUsage, MemoryOps, UsageRole, validate_allocation_size,
    };
    use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QuerySetOps};
    use fandhe_silicon_core::validation::{
        ValidationCallback, ValidationIntake, ValidationReporter,
    };
    use objc2::rc::Retained;
    use objc2::runtime::{NSObjectProtocol, ProtocolObject};
    use objc2::sel;
    // コマンドラインのプログラムで `MTLCreateSystemDefaultDevice` が既定の device を返すには、
    // Core Graphics がリンクされている必要がある。参照を置いてリンクを確実にする（シンボルは使わない）。
    use objc2_core_graphics as _;
    #[cfg(feature = "artifact-inspection")]
    use objc2_foundation::{NSArray, NSURL};
    use objc2_foundation::{NSProcessInfo, NSRange, NSString};
    #[cfg(feature = "graphics")]
    use objc2_metal::MTLRenderCommandEncoder;
    #[cfg(feature = "artifact-inspection")]
    use objc2_metal::{MTLBinaryArchive, MTLBinaryArchiveDescriptor};
    use objc2_metal::{
        MTLBlitCommandEncoder, MTLBuffer, MTLCommandBuffer, MTLCommandBufferStatus,
        MTLCommandEncoder, MTLCommandQueue, MTLCompileOptions, MTLComputeCommandEncoder,
        MTLComputePipelineDescriptor, MTLComputePipelineReflection, MTLComputePipelineState,
        MTLCreateSystemDefaultDevice, MTLDataType, MTLDevice, MTLFunction,
        MTLFunctionConstantValues, MTLGPUFamily, MTLLibrary, MTLMathFloatingPointFunctions,
        MTLMathMode, MTLPipelineOption, MTLResourceOptions, MTLSize,
    };
    #[cfg(feature = "graphics")]
    use objc2_metal::{
        MTLClearColor, MTLCompareFunction, MTLDepthStencilDescriptor, MTLDepthStencilState,
        MTLLoadAction, MTLRenderPassColorAttachmentDescriptor, MTLRenderPassDescriptor,
        MTLStoreAction,
    };
    use objc2_metal::{
        MTLCounterSampleBuffer, MTLCounterSampleBufferDescriptor, MTLCounterSamplingPoint,
        MTLCounterSet, MTLStorageMode,
    };
    #[cfg(feature = "fault-injection")]
    use objc2_metal::{MTLEvent, MTLSharedEvent};
    #[cfg(feature = "graphics")]
    use objc2_metal::{MTLFunctionType, MTLRenderPipelineDescriptor, MTLRenderPipelineState};
    #[cfg(feature = "graphics")]
    use objc2_metal::{
        MTLPixelFormat, MTLTexture, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage,
    };

    /// 計画をライブラリのコンパイルのオプションにする。`create_pipeline` から呼ばれる。
    ///
    /// 既定の計画は `None`（既定のオプション）を返す。そうでなければ新しいオプションに、計画が求める
    /// 数学モード・関数の精度だけを設定する（言語版などほかの設定は呼ばない）。設定の関数を持たない
    /// 環境では、Metal の設定の API を呼ぶ前に `Unsupported` を返し、既定のオプションで黙って作らない。
    fn compile_options(
        plan: CompilePlan,
    ) -> Result<Option<Retained<MTLCompileOptions>>, ContractError> {
        if plan == CompilePlan::default() {
            return Ok(None);
        }
        let unsupported = || ContractError::Unsupported {
            op: "create_pipeline",
            backend: BACKEND,
        };
        let options = MTLCompileOptions::new();
        if plan.safe_math {
            if !options.respondsToSelector(sel!(setMathMode:)) {
                return Err(unsupported());
            }
            options.setMathMode(MTLMathMode::Safe);
        }
        if plan.precise_functions {
            if !options.respondsToSelector(sel!(setMathFloatingPointFunctions:)) {
                return Err(unsupported());
            }
            options.setMathFloatingPointFunctions(MTLMathFloatingPointFunctions::Precise);
        }
        Ok(Some(options))
    }

    /// この背後実装の種類。エラーの `backend` と `Device::backend` の値。
    const BACKEND: BackendKind = BackendKind::Metal;

    /// 診断の `backend_name`。
    const BACKEND_NAME: &str = "metal";

    /// Metal が扱うテクスチャの 1 辺の上限として `LimitsTable` に載せる値。
    const MAX_TEXTURE_SIZE: u32 = 16384;

    /// この背後実装のプロセスの中で、device を作るごとに 1 つ増える世代の源。1 から始まる。
    static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

    /// この背後実装の provider の `request` が呼ばれた回数（feature `fault-injection` のビルドだけで数える）。
    #[cfg(feature = "fault-injection")]
    static REQUEST_CALLS: AtomicU64 = AtomicU64::new(0);

    /// provider の `request` の入口で最初に呼ぶ。feature `fault-injection` の無いビルドでは何もしない。
    fn note_request_call() {
        #[cfg(feature = "fault-injection")]
        REQUEST_CALLS.fetch_add(1, Ordering::SeqCst);
    }

    /// この背後実装の provider（`MetalDeviceProvider` と差し込みの provider）の `request` が、プロセスの開始から呼ばれた回数。
    ///
    /// 要求の検査で拒んだ呼び出しも数える。数は戻せない。試験・診断用で、feature `fault-injection` の裏にある。
    #[cfg(feature = "fault-injection")]
    pub fn request_call_count() -> u64 {
        REQUEST_CALLS.load(Ordering::SeqCst)
    }

    /// `request` の中の呼び出しの結果を `None` に差し替える指示。
    ///
    /// 本物の `request` は `Faults::default()`（何も差し替えない）で同じ関数を通る。
    /// feature `fault-injection` の提供型は、`default_device_none`・`command_queue_none` のどちらかを `true` にして呼ぶ。
    #[derive(Clone, Copy, Default)]
    struct Faults {
        /// `MTLCreateSystemDefaultDevice` を呼ばずに、結果を `None` として扱う。
        default_device_none: bool,
        /// `newCommandQueue` の結果を `None` として扱う（device は本物を取る）。
        command_queue_none: bool,
        /// 能力の判定の材料を捕捉せず、捕捉の失敗として扱う（`query` は family の行で `S0` を返す）。
        capability_capture_fails: bool,
        /// `Some(c)` なら、能力の判定の材料を捕捉し直し、世代が `c` より高い Apple の family の
        /// `supportsFamily` を呼ばずに `NO` と答える（`Some(0)` はどの世代も `NO`）。
        apple_family_no_above: Option<u8>,
    }

    /// 要求の組み合わせを照らし、device を作って返す。本物の `request` と差し込みの型が共有する。
    ///
    /// 照らす順は、背後実装、プロファイル（`Graphics` の feature、`CpuOnly`、未知の値）、所有形態。
    /// 最初に当たったものを返し、そのあいだは Metal の呼び出しをしない。
    fn request_with(req: DeviceRequest, faults: Faults) -> Result<Box<dyn Device>, ContractError> {
        if req.backend != BACKEND {
            return Err(ContractError::InvalidCombination(format!(
                "Metal provider cannot serve backend {:?}",
                req.backend
            )));
        }
        match req.profile {
            Profile::ComputeOnly => {}
            Profile::Graphics => {
                #[cfg(not(feature = "graphics"))]
                return Err(ContractError::InvalidCombination(
                    "profile Graphics requires the `graphics` feature of the contract crate".into(),
                ));
            }
            Profile::CpuOnly => {
                return Err(ContractError::InvalidCombination(format!(
                    "backend {BACKEND:?} does not serve profile {:?}",
                    req.profile
                )));
            }
            _ => {
                return Err(ContractError::InvalidCombination(
                    "unknown device profile".into(),
                ));
            }
        }
        match req.ownership {
            DeviceOwnership::ProductIndependent => {}
            DeviceOwnership::Shared => {
                return Err(ContractError::Unsupported {
                    op: "request(DeviceOwnership::Shared)",
                    backend: BACKEND,
                });
            }
            DeviceOwnership::Imported { .. } => {
                return Err(ContractError::Unsupported {
                    op: "request(DeviceOwnership::Imported)",
                    backend: BACKEND,
                });
            }
            _ => {
                return Err(ContractError::InvalidCombination(
                    "unknown device ownership".into(),
                ));
            }
        }

        let injected = if faults.default_device_none {
            " (injected)"
        } else {
            ""
        };
        let device = if faults.default_device_none {
            None
        } else {
            MTLCreateSystemDefaultDevice()
        }
        .ok_or_else(|| {
            ContractError::DeviceUnavailable(format!(
                "MTLCreateSystemDefaultDevice returned None{injected}"
            ))
        })?;

        let queue_injected = if faults.command_queue_none {
            " (injected)"
        } else {
            ""
        };
        let queue = if faults.command_queue_none {
            None
        } else {
            device.newCommandQueue()
        }
        .ok_or_else(|| {
            ContractError::DeviceUnavailable(format!(
                "newCommandQueue returned None{queue_injected}"
            ))
        })?;

        let exhausted =
            || ContractError::DeviceUnavailable("device counter space is exhausted".into());
        let id = __backend_next_device_id().ok_or_else(exhausted)?;
        let generation = take_next(&NEXT_GENERATION).ok_or_else(exhausted)?;

        let limits = LimitsTable {
            max_buffer_bytes: u64::try_from(device.maxBufferLength()).unwrap_or(u64::MAX),
            max_dispatch_dims: [u32::MAX; 3],
            max_texture_size: MAX_TEXTURE_SIZE,
        };
        let adapter_name = device.name().to_string();

        let mut created = MetalDevice::new(id, generation, adapter_name, limits, device, queue);
        if let Some(ceiling) = faults.apple_family_no_above {
            created.capabilities = Some(capture_with_no_above(&created.device, Some(ceiling)));
        }
        if faults.capability_capture_fails {
            created.capabilities = None;
        }
        #[cfg(feature = "graphics")]
        let created = {
            let mut created = created;
            created.graphics_enabled = matches!(req.profile, Profile::Graphics);
            created
        };
        Ok(Box::new(created))
    }

    /// Metal の背後実装で device を作る入口。
    ///
    /// `request` は `Metal` の背後実装・`ComputeOnly`（`graphics` feature が有効なら `Graphics` も）・
    /// `ProductIndependent` の組だけを受ける。`ProductIndependent` では、呼ぶたびに新しい device と
    /// コマンドキューを作り、共有しない。
    #[derive(Debug, Clone, Copy, Default)]
    pub struct MetalDeviceProvider;

    impl DeviceProvider for MetalDeviceProvider {
        /// 要求を照らしてから Metal の既定の device を取り、device を作る。
        ///
        /// - 背後実装が Metal でない、`CpuOnly`、`graphics` が無効での `Graphics`:
        ///   `InvalidCombination`（device を作る前）。
        /// - `Shared`・`Imported`: `Unsupported`（device を作る前）。
        /// - 既定の device またはコマンドキューが得られない: `DeviceUnavailable`。
        ///
        /// 別の背後実装へは切り替えない。
        fn request(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
            note_request_call();
            request_with(req, Faults::default())
        }
    }

    /// 既定の device の取得が `None` を返した場合を作る差し込み用の入口。実際の故障ではない。
    ///
    /// 要求の検査は `MetalDeviceProvider` と同じで、検査を通ったら `MTLCreateSystemDefaultDevice` を
    /// 呼ばずに、その結果を `None` として扱い、`DeviceUnavailable` を返す（device に触らない）。
    /// 初期化失敗の経路を、実機の故障なしで通すための試験・診断用で、feature `fault-injection` の裏にある。
    #[cfg(feature = "fault-injection")]
    #[derive(Debug, Clone, Copy, Default)]
    pub struct MetalDefaultDeviceNoneProvider;

    #[cfg(feature = "fault-injection")]
    impl DeviceProvider for MetalDefaultDeviceNoneProvider {
        /// 検査を通ったら、既定の device の取得の結果を `None` に差し替えて `DeviceUnavailable` を返す。
        fn request(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
            note_request_call();
            request_with(
                req,
                Faults {
                    default_device_none: true,
                    ..Faults::default()
                },
            )
        }
    }

    /// コマンドキューの作成が `None` を返した場合を作る差し込み用の入口。実際の故障ではない。
    ///
    /// 要求の検査は `MetalDeviceProvider` と同じで、検査を通ったら本物の既定の device を取り、
    /// `newCommandQueue` の結果を `None` として扱い、`DeviceUnavailable` を返す（device に触る）。
    /// 初期化失敗の経路を通すための試験・診断用で、feature `fault-injection` の裏にある。
    #[cfg(feature = "fault-injection")]
    #[derive(Debug, Clone, Copy, Default)]
    pub struct MetalCommandQueueNoneProvider;

    #[cfg(feature = "fault-injection")]
    impl DeviceProvider for MetalCommandQueueNoneProvider {
        /// 検査を通ったら、コマンドキューの作成の結果を `None` に差し替えて `DeviceUnavailable` を返す。
        fn request(req: DeviceRequest) -> Result<Box<dyn Device>, ContractError> {
            note_request_call();
            request_with(
                req,
                Faults {
                    command_queue_none: true,
                    ..Faults::default()
                },
            )
        }
    }

    /// device が持つバッファの 1 本。
    struct BufferEntry {
        /// Metal のバッファ。`free` で表から外すまで device が保持する。
        buffer: Retained<ProtocolObject<dyn MTLBuffer>>,
        /// このバッファの識別子（slot）。Metal のバッファを作るときに 1 度だけ払い出し、再利用の一覧を出入りしても変わらない。
        slot: u64,
        /// 払い出したときの世代。`free` はロストの後でも、これと一致するハンドルなら外す。
        generation: u64,
        /// このバッファを使っている投入の通し番号の組。`commit_records` が確定の前に足す。
        in_flight: InFlightUses,
        /// 確保のときに受けた用途。読み書きの用途の検査はこの値で判定する。
        usage: BufferUsage,
        /// 確保のときに `newBufferWithLength_options` へ渡した長さ（`allocate` が受けた `byte_len`）。
        /// 再利用の一覧は同じ長さの項目だけを返すので、再利用しても値は変わらない。
        /// 用途・範囲・コピーの照らしは `MTLBuffer::length()` を呼ばずにこの値を使う。
        /// 値は `MTLBuffer::length()` を超えない。`read_range` などの unsafe の範囲の根拠になる。
        allocation_len: u64,
    }

    /// device のバッファの表。識別子は device ごとに 1 から払い出す。
    struct Buffers {
        /// 次に払い出すバッファの識別子。
        next_id: u64,
        /// 識別子からバッファへの表。
        map: HashMap<u64, BufferEntry>,
        /// 次に払い出す slot。
        next_slot: u64,
        /// 解放されたバッファの再利用の一覧。入っているのは全バイトが 0 のバッファだけ。
        pool: SizePool<Retained<ProtocolObject<dyn MTLBuffer>>>,
        /// 表から外したが、使った投入が終わっていないバッファの一覧。ゼロ化も再利用の一覧への回しもまだしていない。
        /// 終わったものは回収の点で外してゼロ化し、再利用の一覧へ回す。device の Drop ではゼロ化せずに落とす。
        pending: PendingReleases<BufferEntry>,
    }

    /// device のパイプラインの表。識別子は device ごとに 1 から払い出す。
    struct Pipelines {
        /// 次に払い出すパイプラインの識別子の源。`take_next` で払い出す。
        /// compute と描画のパイプラインが 1 つの源を分け合うので、どちらの表でも番号は重ならない。
        next_id: AtomicU64,
        /// 識別子から（パイプライン状態, 作成時に渡された `BindingLayout` の写し）への表。
        /// パイプラインの破棄の口は無く、作った分だけ件数が増え続ける（上限も無い）。
        map: HashMap<
            u64,
            (
                Retained<ProtocolObject<dyn MTLComputePipelineState>>,
                BindingLayout,
            ),
        >,
        /// 識別子から描画のパイプラインへの表（TASK-842 のポインタ）。`map` とは別なので、描画の handle を
        /// dispatch に渡すと `map` に無い handle として拒まれる。破棄の口も上限も無いのは `map` と同じ。
        #[cfg(feature = "graphics")]
        render: HashMap<u64, RenderPipelineEntry>,
    }

    /// 描画のパイプラインの表の項目。形式と `layout` は作成の時点の値で、後から変わらない。
    ///
    /// 描画を記録する操作は `Unsupported` を返すので、欄を読み出すのは device の要る試験だけ。
    #[cfg(feature = "graphics")]
    #[cfg_attr(not(test), allow(dead_code))]
    struct RenderPipelineEntry {
        /// 描画のパイプライン状態。
        state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
        /// 色の添え物 0 の形式。
        color_format: PixelFormat,
        /// 深度の形式。深度なしの作成では `None`。
        depth_format: Option<DepthFormat>,
        /// 作成時に渡された `BindingLayout` の写し。
        layout: BindingLayout,
    }

    /// ゼロ化に使う 0 の並び。`free` の中で大きな領域を確保しないよう、固定長を繰り返し書く。
    const ZEROS: [u8; 4096] = [0; 4096];

    /// Metal の device 1 つ。`DeviceProvider::request` が作る。
    ///
    /// device・コマンドキュー・バッファは、この値が持つ（Drop で解放される）。
    /// バッファは shared の storage で確保し、読み書きは CPU からの `contents()` 越しのコピーで行う。
    struct MetalDevice {
        /// この背後実装の中で device ごとに別の識別子。ハンドルの払い出し元の照合に使う。
        id: u64,
        /// 世代。device を作るときに取り、模擬のロストの 1 回目で取り直す。読むのは `current_generation`。
        generation: AtomicU64,
        /// ロストの状態（理由とコールバック）。模擬のロストと実際のロストの検出が共有する。
        lost: super::LostState,
        /// 実際のロストの印（TASK-192）。`observe_group` が、ロストを示すエラーで終わったコマンドバッファを見たら立てる
        /// （錠の中でも立ててよい）。ロストへの移しと通知は、錠を持たない所で `enter_observed_loss` が行う。下ろす所は無い。
        loss_seen: AtomicBool,
        /// 検証の報告の受け口。登録を保持するだけで、報告は出さない。
        validation: ValidationReporter,
        /// 作るときに指定された所有形態。
        ownership: DeviceOwnership,
        /// `MTLDevice::name` の文字列。
        adapter_name: String,
        /// 作るときに計算した上限の表。
        limits: LimitsTable,
        /// 作るときに捕捉した能力の判定の材料。`None` は捕捉の失敗（差し込みでだけ作られる）。
        capabilities: Option<MetalCapabilitySnapshot>,
        /// 既定の device。
        device: Retained<ProtocolObject<dyn MTLDevice>>,
        /// コマンドキュー。`submit`・`submit_many` がコマンドバッファをここから 1 つ作る。
        queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
        /// バッファの表。
        buffers: Mutex<Buffers>,
        /// パイプラインの表。作成した状態は device が持ち、破棄の口は持たない。
        pipelines: Mutex<Pipelines>,
        /// 開いている（まだ投入も破棄もされていない）記録先の識別子と、積んだ dispatch とバッファのコピー・クリアの記録の表。hook と共有する。
        open: Arc<OpenEncoders>,
        /// 投入済みの表。Objective-C の型を持つので、この錠の中だけに置く。
        submissions: Mutex<Submissions<Vec<CommandBuffer>>>,
        /// 作るときに捕捉した、問合せの組の使えるかと刻みの周期。
        query_support: QuerySetSupport,
        /// 名前が timestamp の counter set。標本の入れ物を作るときに使う。
        timestamp_counter_set: Option<Retained<ProtocolObject<dyn MTLCounterSet>>>,
        /// 問合せの組の表。錠の順は、この表の錠、投入済みの表の錠。Metal の呼び出しの間は握らない。
        query_sets: Mutex<QuerySetTable<MetalSampleBuffer>>,
        /// `Profile::Graphics` で作った device だけ `true`。`graphics()` が `Some` を返す条件。
        #[cfg(feature = "graphics")]
        graphics_enabled: bool,
        /// 描画先のテクスチャの表（色と深度）。テクスチャを作る間は錠を握らない。
        #[cfg(feature = "graphics")]
        targets: Mutex<TargetTable<TargetEntry>>,
        /// 作った描画の記録先の表。投入せずに捨てた記録先も、device の破棄まで残る。錠は Metal の呼び出しの間は握らない。
        #[cfg(feature = "graphics")]
        render_encoders: Mutex<TargetTable<RenderRecording>>,
        /// `create_texture` が作ったテクスチャの表。テクスチャを作る間は錠を握らない。
        #[cfg(feature = "graphics")]
        textures: Mutex<TargetTable<Retained<ProtocolObject<dyn MTLTexture>>>>,
        /// 試験専用。`Some` の間は `commit_records` が確定を遅らせ、ここに溜める（`None` なら従来どおり即確定）。
        /// 確定していないコマンドバッファは完了しないので、登録の時点で未完了の状態を決定的に作れる。
        /// 製品のビルドには存在しない。
        #[cfg(test)]
        commit_hold: Mutex<Option<Vec<CommandBuffer>>>,
        /// 試験専用。`allocate` が Metal の確保 API（`newBufferWithLength_options`）を呼んだ回数の通算。
        /// 呼ぶ直前に 1 つ増やす。製品のビルドには存在しない。
        #[cfg(test)]
        native_allocation_calls: AtomicU64,
        /// 試験専用。描画先のテクスチャの作成（`newTextureWithDescriptor`）の回数と差し込み（TASK-382 のポインタ）。
        /// 製品のビルドには存在しない。
        #[cfg(all(test, feature = "graphics"))]
        target_creation: TargetCreationProbe,
        /// 試験用の門の値と共有の event（TASK-319）。門の上限の見張りのスレッドと共有する。
        #[cfg(feature = "fault-injection")]
        gate: Arc<Mutex<GateInner>>,
        /// 試験専用。差し込んだエラーの値と、それを持たせるコマンドバッファ（TASK-192 の差し込みの試験が積む）。
        /// 見るのは分類（`observe_group`）だけで、`group_state` は見ない。`observe_group` はここにあるコマンドバッファを
        /// `Error` で終わったものとし、この値を同じ判定（`observe_buffer`）に通す。
        /// 参照を持つので、同じ番地の別のコマンドバッファに当たらない。製品のビルドには存在しない。
        #[cfg(test)]
        injected_errors: Mutex<Vec<(CommandBuffer, isize)>>,
    }

    /// 試験専用。描画先のテクスチャの作成を呼びに来た回数と、何回目を作れなかったことにするか。
    #[cfg(all(test, feature = "graphics"))]
    #[derive(Default)]
    struct TargetCreationProbe {
        /// 作成を呼びに来た回数の通算（差し込みで作らなかった回も数える）。
        calls: AtomicU64,
        /// 作れなかったことにする回。0 は差し込みなし。
        fail_at: AtomicU64,
    }

    #[cfg(all(test, feature = "graphics"))]
    impl TargetCreationProbe {
        /// 回数を 1 つ増やし、この回を作れなかったことにするなら `true`。
        fn fails_now(&self) -> bool {
            let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
            self.fail_at.load(Ordering::SeqCst) == call
        }

        /// 今から `nth` 回目（1 から）の作成を、作れなかったことにする。
        fn fail_nth_from_now(&self, nth: u64) {
            let call = self.calls.load(Ordering::SeqCst) + nth;
            self.fail_at.store(call, Ordering::SeqCst);
        }
    }

    /// 試験用の門の錠の中身。値の状態と、最初の `arm_gate` で作る共有の event。
    #[cfg(feature = "fault-injection")]
    #[derive(Default)]
    struct GateInner {
        values: super::GateValues,
        event: Option<Retained<ProtocolObject<dyn MTLSharedEvent>>>,
    }

    /// 積んだ門を全部開ける。仕込みも外す。event の値は上げるだけで下げない。
    #[cfg(feature = "fault-injection")]
    fn open_gates(inner: &mut GateInner) {
        if let Some(value) = inner.values.open_all()
            && let Some(event) = inner.event.as_ref()
        {
            event.setSignaledValue(value);
        }
    }

    /// 上限の過ぎた値 `value` の門を開ける。もう開いていれば何もしない。
    #[cfg(feature = "fault-injection")]
    fn expire_gate(inner: &mut GateInner, value: u64) {
        if let Some(value) = inner.values.expire(value)
            && let Some(event) = inner.event.as_ref()
        {
            event.setSignaledValue(value);
        }
    }

    /// 門が仕込まれていれば、コマンドバッファに門の待ちを積み、その値を返す。仕込みは外さない。
    ///
    /// `commit_records` が、どの encoder も開く前に呼ぶ。仕込みが無ければ何も積まずに `Ok(None)`。
    /// 値が尽きているか event が無いときは、何も積まずに `BackendFailure` を返す。
    #[cfg(feature = "fault-injection")]
    fn encode_gate_wait(
        inner: &GateInner,
        buffer: &CommandBuffer,
    ) -> Result<Option<u64>, ContractError> {
        let failure = |detail: &str| ContractError::BackendFailure {
            op: "submit",
            backend: BACKEND,
            detail: detail.into(),
        };
        let Some(value) = inner
            .values
            .next_wait()
            .map_err(|_| failure("gate value space is exhausted"))?
        else {
            return Ok(None);
        };
        let event = inner
            .event
            .as_ref()
            .ok_or_else(|| failure("gate event is missing"))?;
        let event: &ProtocolObject<dyn MTLEvent> = ProtocolObject::from_ref(&**event);
        buffer.encodeWaitForEvent_value(event, value);
        Ok(Some(value))
    }

    /// 値 `value` の門の上限の見張りを、別のスレッドで始める。
    ///
    /// スレッドは `GATE_EXPIRY` だけ眠り、門の錠だけを取って `expire_gate` を呼んで終わる。バッファ・投入済みの表・
    /// callback には触らない。スレッドを始められなければ `BackendFailure` を返す（呼び出し側は確定しない）。
    #[cfg(feature = "fault-injection")]
    fn spawn_gate_expiry(gate: &Arc<Mutex<GateInner>>, value: u64) -> Result<(), ContractError> {
        let shared = Arc::clone(gate);
        std::thread::Builder::new()
            .name("metal-gate-expiry".into())
            .spawn(move || {
                std::thread::sleep(super::GATE_EXPIRY);
                let mut inner = shared.lock().unwrap_or_else(|e| e.into_inner());
                expire_gate(&mut inner, value);
            })
            .map(drop)
            .map_err(|e| ContractError::BackendFailure {
                op: "submit",
                backend: BACKEND,
                detail: format!("gate expiry thread could not start: {e}"),
            })
    }

    /// 投入した 1 つのコマンドバッファ。
    type CommandBuffer = Retained<ProtocolObject<dyn MTLCommandBuffer>>;

    /// 列の各コマンドバッファの `status()` を写して、列の状態を求める。ロストの印は立てない。
    ///
    /// 回収する分類は、印を立てる `MetalDevice::observe_group` を使う。
    fn group_state(group: &Vec<CommandBuffer>) -> GroupState {
        group_state_of(group.iter().map(|buffer| {
            let status = buffer.status();
            if status == MTLCommandBufferStatus::Error {
                BufState::Failed
            } else if status == MTLCommandBufferStatus::Completed {
                BufState::Done
            } else {
                BufState::Running
            }
        }))
    }

    /// Metal のバッファ（参照を保持する）。
    type MetalBuffer = Retained<ProtocolObject<dyn MTLBuffer>>;
    /// 問合せの組の標本の入れ物。
    type MetalSampleBuffer = Retained<ProtocolObject<dyn MTLCounterSampleBuffer>>;

    /// 投入の時に compute encoder へ積む 1 件。記録を、Metal の呼び出しにそのまま渡せる値へ変換したもの。
    ///
    /// 変換で失敗しうる処理（`usize` への変換・表の引き直し）は `prepare_groups` が済ませる。
    /// 積む側（`encode_run`）は、この値を順に渡すだけで失敗しない。
    struct PreparedDispatch {
        pipeline_id: u64,
        state: Retained<ProtocolObject<dyn MTLComputePipelineState>>,
        /// （バッファ, offset, index）。バッファは `Retained` で持つ。
        bindings: Vec<(MetalBuffer, usize, usize)>,
        /// （bytes の写し, index）。
        constants: Vec<(Vec<u8>, usize)>,
        /// （長さ, index）。
        threadgroup_memory: Vec<(usize, usize)>,
        /// `threadgroup_memory` の index（積み方の計画が見る）。
        threadgroup_indices: Vec<u32>,
        grid: MTLSize,
        threads: MTLSize,
    }

    /// 投入の時に blit encoder へ積む 1 件。記録を、Metal の呼び出しにそのまま渡せる値へ変換したもの。
    ///
    /// 変換で失敗しうる処理（`usize` への変換・表の引き直し）は `prepare_transfers` が済ませる。
    enum PreparedTransfer {
        Copy {
            src: MetalBuffer,
            src_offset: usize,
            dst: MetalBuffer,
            dst_offset: usize,
            size: usize,
        },
        Clear {
            buffer: MetalBuffer,
            offset: usize,
            size: usize,
        },
    }

    /// 投入の時に command buffer へ順に積む 1 つ分。compute encoder の run の並びか、blit encoder 1 つ分。
    enum Step {
        Compute(Vec<Vec<(PreparedDispatch, bool)>>),
        Blit(Vec<PreparedTransfer>),
    }

    /// `NSUInteger` に収まらない値は、切り詰めずに `InvalidArgument` にする。
    fn to_usize(value: impl TryInto<usize>) -> Result<usize, ContractError> {
        value
            .try_into()
            .map_err(|_| ContractError::InvalidArgument("value does not fit usize".into()))
    }

    /// 記録先ごとの記録を `PreparedDispatch` にする。バッファ・パイプラインは表から `Retained` を写す。
    ///
    /// 表に無いもの・`usize` に収まらない値は `InvalidArgument`（積み始める前に返る）。
    fn prepare_groups(
        buffers: &Buffers,
        pipelines: &Pipelines,
        records: Vec<Vec<DispatchRecord>>,
    ) -> Result<Vec<Vec<PreparedDispatch>>, ContractError> {
        let size = |dims: [u32; 3]| -> Result<MTLSize, ContractError> {
            Ok(MTLSize {
                width: to_usize(dims[0])?,
                height: to_usize(dims[1])?,
                depth: to_usize(dims[2])?,
            })
        };
        let mut groups = Vec::with_capacity(records.len());
        for group in records {
            let mut prepared = Vec::with_capacity(group.len());
            for record in group {
                let Some((state, _)) = pipelines.map.get(&record.pipeline) else {
                    return Err(ContractError::InvalidArgument(
                        "pipeline handle is not in this device's table".into(),
                    ));
                };
                let mut bindings = Vec::with_capacity(record.bindings.len());
                for binding in &record.bindings {
                    let Some(entry) = buffers.map.get(&binding.buffer_id) else {
                        return Err(ContractError::InvalidArgument(format!(
                            "a bound buffer was freed before submit (binding slot {})",
                            binding.slot
                        )));
                    };
                    bindings.push((
                        entry.buffer.clone(),
                        to_usize(binding.offset)?,
                        to_usize(binding.slot)?,
                    ));
                }
                let mut constants = Vec::with_capacity(record.constants.len());
                for (slot, bytes) in record.constants {
                    constants.push((bytes, to_usize(slot)?));
                }
                let mut threadgroup_memory = Vec::with_capacity(record.threadgroup_memory.len());
                for (index, bytes) in &record.threadgroup_memory {
                    threadgroup_memory.push((to_usize(*bytes)?, to_usize(*index)?));
                }
                prepared.push(PreparedDispatch {
                    pipeline_id: record.pipeline,
                    state: state.clone(),
                    bindings,
                    constants,
                    threadgroup_memory,
                    threadgroup_indices: record
                        .threadgroup_memory
                        .iter()
                        .map(|(index, _)| *index)
                        .collect(),
                    grid: size(record.dispatch_dims)?,
                    threads: size(record.threads_per_threadgroup)?,
                });
            }
            groups.push(prepared);
        }
        Ok(groups)
    }

    /// コピー・クリアの記録を `PreparedTransfer` にする。バッファは表から `Retained` を写す。
    ///
    /// 表に無いもの・`usize` に収まらない値は `InvalidArgument`（積み始める前に返る）。
    fn prepare_transfers(
        buffers: &Buffers,
        records: Vec<TransferRecord>,
    ) -> Result<Vec<PreparedTransfer>, ContractError> {
        let get = |buffer: RecordedBuffer| -> Result<MetalBuffer, ContractError> {
            buffers
                .map
                .get(&buffer.buffer_id)
                .map(|entry| entry.buffer.clone())
                .ok_or_else(|| {
                    ContractError::InvalidArgument(
                        "a copied or cleared buffer was freed before submit".into(),
                    )
                })
        };
        let mut prepared = Vec::with_capacity(records.len());
        for record in records {
            prepared.push(match record {
                TransferRecord::Copy {
                    src,
                    src_offset,
                    dst,
                    dst_offset,
                    size,
                } => PreparedTransfer::Copy {
                    src: get(src)?,
                    src_offset: to_usize(src_offset)?,
                    dst: get(dst)?,
                    dst_offset: to_usize(dst_offset)?,
                    size: to_usize(size)?,
                },
                TransferRecord::Clear {
                    buffer,
                    offset,
                    size,
                } => PreparedTransfer::Clear {
                    buffer: get(buffer)?,
                    offset: to_usize(offset)?,
                    size: to_usize(size)?,
                },
            });
        }
        Ok(prepared)
    }

    /// 開いた blit encoder 1 つに、コピー・クリアを順に積んで閉じる。失敗しうる処理を持たない。
    fn encode_transfers(
        encoder: &ProtocolObject<dyn MTLBlitCommandEncoder>,
        transfers: Vec<PreparedTransfer>,
    ) {
        for transfer in transfers {
            match transfer {
                // 0 埋めの呼び出しは safe な関数だが、範囲と、CPU の読み書きとの重なりは、この背後実装が確かめる。前提はコピーと同じで、
                // `buffer` は生きた `Retained`、`offset + size` は確保長以下、両方とも 4 の倍数で `size` は 0 でないことを記録の時点に
                // 確かめた。`buffer` を使う投入が終わるまで CPU は読み書きせず、ゼロ化も再利用の一覧への回しもしない
                // （`in_flight`・`check_not_in_use`・`free`・`release_finished` が守る）。
                PreparedTransfer::Clear {
                    buffer,
                    offset,
                    size,
                } => encoder.fillBuffer_range_value(&buffer, NSRange::new(offset, size), 0),
                PreparedTransfer::Copy {
                    src,
                    src_offset,
                    dst,
                    dst_offset,
                    size,
                } => {
                    // SAFETY: `copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size` に渡す `src`・`dst` は、
                    // 投入の時に表から写した `Retained` で、積み込みの間は生きており、command buffer が完了まで参照を保つ。
                    // 記録の時点に `validate_buffer_range` で、offset と `size` の終端が各バッファの長さ以下であることを確かめ、
                    // 投入の時点に識別子と世代で記録したバッファと同じバッファであることを確かめた（終端はあふれない）。
                    // `src` と `dst` は別のバッファであることを記録の時点に確かめた。offset と `size` は 4 の倍数であることを確かめた。
                    // `src`・`dst` を使う投入が終わるまで CPU は読み書きせず、ゼロ化も再利用の一覧への回しもしない。この投入の通し番号を
                    // 確定の前に両方の `in_flight` へ足し、`upload`・`download_*` の `check_not_in_use` と、`free`・`release_finished` が、
                    // そのバッファを使った投入がすべて完了していることを、表の錠と投入の錠の中で同じ判定（`InFlightUses::in_use`）で確かめる。
                    unsafe {
                        encoder.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                            &src, src_offset, &dst, dst_offset, size,
                        )
                    };
                }
            }
        }
        encoder.endEncoding();
    }

    /// 開いた compute encoder 1 つに、run の記録を順に積んで閉じる。失敗しうる処理を持たない。
    ///
    /// `run` の各要素の真偽は、`setComputePipelineState` を呼ぶか（積み方の計画が決める）。
    fn encode_run(
        encoder: &ProtocolObject<dyn MTLComputeCommandEncoder>,
        run: Vec<(PreparedDispatch, bool)>,
    ) {
        for (dispatch, set_pipeline) in run {
            if set_pipeline {
                encoder.setComputePipelineState(&dispatch.state);
            }
            set_bindings(encoder, &dispatch.bindings);
            set_constants(encoder, &dispatch.constants);
            set_threadgroup_memory(encoder, &dispatch.threadgroup_memory);
            encoder.dispatchThreadgroups_threadsPerThreadgroup(dispatch.grid, dispatch.threads);
        }
        encoder.endEncoding();
    }

    /// 束縛のバッファを、それぞれの index に offset つきで設定する。
    fn set_bindings(
        encoder: &ProtocolObject<dyn MTLComputeCommandEncoder>,
        bindings: &[(MetalBuffer, usize, usize)],
    ) {
        for (buffer, offset, index) in bindings {
            // SAFETY: `setBuffer_offset_atIndex` に渡す `buffer` は `Retained` で持った生きたバッファで、
            // 参照を保持する command buffer に積むので GPU が使う間も生きている。`offset` は記録の時点で
            // 確保の長さ以下かつ 4 の倍数（`BUFFER_OFFSET_ALIGN`）であることを確かめた。`index` は記録の時点で 0〜30 であることを確かめた。
            // このバッファを使う投入が終わるまで CPU は読み書きしない（読み書きと解放は、そのバッファを使った投入がすべて
            // 完了していることを表の錠と投入の錠の中で確かめてから行う）。
            unsafe { encoder.setBuffer_offset_atIndex(Some(buffer), *offset, *index) };
        }
    }

    /// 定数の bytes を、それぞれの index に値渡しで設定する。
    fn set_constants(
        encoder: &ProtocolObject<dyn MTLComputeCommandEncoder>,
        constants: &[(Vec<u8>, usize)],
    ) {
        for (bytes, index) in constants {
            let pointer = NonNull::from(bytes.as_slice()).cast::<c_void>();
            // SAFETY: `setBytes_length_atIndex` に渡す `pointer` は、長さ 1〜4096 の `Vec<u8>` の先頭で、
            // 呼び出しの間は `constants` が借用しているので生きている。長さは `bytes.len()` と同じで、
            // 記録の時点で 1〜4096 であることを確かめた。`index` は記録の時点で 0〜30 であることを確かめた。
            // 値は呼び出しの中でコピーされるので、戻った後にポインタは使われない。
            unsafe { encoder.setBytes_length_atIndex(pointer, bytes.len(), *index) };
        }
    }

    /// 共有メモリの長さを、それぞれの index に設定する。
    fn set_threadgroup_memory(
        encoder: &ProtocolObject<dyn MTLComputeCommandEncoder>,
        threadgroup_memory: &[(usize, usize)],
    ) {
        for (length, index) in threadgroup_memory {
            // SAFETY: `setThreadgroupMemoryLength_atIndex` に渡す共有メモリの長さは、記録の時点で 16 の倍数で、
            // パイプラインの固定の分との合計が device の上限以下であることを確かめた。
            // `index` は記録の時点で 0〜30 であることを確かめた。ポインタは渡さない。
            unsafe { encoder.setThreadgroupMemoryLength_atIndex(*length, *index) };
        }
    }

    impl MetalDevice {
        /// いまの世代。投入の印・バッファのハンドルの払い出しと照合は、この値を読む。
        fn current_generation(&self) -> u64 {
            self.generation.load(Ordering::Acquire)
        }

        /// ロスト済みなら、呼んだ時点の `generation()` を載せた `DeviceLost` を返す。
        ///
        /// 先に投入済みの表の未回収の列を分類してロストの印を確かめ、印があればロストへ移す（`enter_observed_loss`）。
        /// 錠を持った所からは呼ばない（移しは利用者のコールバックを呼ぶ）。
        /// 移し（`enter_observed_loss`）が `Err` を返したときはそれを返す。
        fn check_not_lost(&self) -> Result<(), ContractError> {
            self.observe_pending();
            self.enter_observed_loss()?;
            super::lost_result(self.lost.is_lost(), self.current_generation())
        }

        /// 列の状態を求め、ロストを示すエラーで終わったコマンドバッファがあればロストの印を立てる（TASK-192）。
        ///
        /// 列の状態は `group_state` と同じ。列の全部のコマンドバッファを読む（失敗の 1 つ目で止めない）。
        /// 投入済みの表の錠の中から呼ばれる。立てるのは原子の印だけで、ロストへの移しと通知はしない。
        fn observe_group(&self, group: &[CommandBuffer]) -> GroupState {
            let states: Vec<BufState> = group
                .iter()
                .map(|buffer| {
                    let status = buffer.status();
                    #[cfg(test)]
                    let injected = self.injected_error_code(buffer);
                    #[cfg(not(test))]
                    let injected: Option<isize> = None;
                    let (state, loss) = observe_buffer(
                        injected.is_some() || status == MTLCommandBufferStatus::Error,
                        status == MTLCommandBufferStatus::Completed,
                        || injected.or_else(|| buffer.error().map(|error| error.code())),
                    );
                    if loss {
                        self.loss_seen.store(true, Ordering::Release);
                    }
                    state
                })
                .collect();
            group_state_of(states)
        }

        /// 投入済みの表の未回収の列を全部 `observe_group` で分類する。回収はしない。`check_not_lost` が呼ぶ。
        fn observe_pending(&self) {
            let subs = self.lock_submissions();
            for group in subs.pending.values() {
                self.observe_group(group);
            }
        }

        /// ロストの印が立っていれば、理由 `Unknown` でロストへ移す（重ねて呼んでも 2 回目以降は何もしない）。錠を持たない所で呼ぶ。
        fn enter_observed_loss(&self) -> Result<(), ContractError> {
            if !self.loss_seen.load(Ordering::Acquire) {
                return Ok(());
            }
            self.enter_lost(DeviceLostReason::Unknown, "device_loss_detection")
        }

        /// ロストへ移す本体。模擬のロスト（`simulate_device_lost`）と実際のロストの検出が共有する。
        ///
        /// 理由を記録し、世代を取り直し、登録された通知先を錠の外で呼んでから、世代の古い完了の callback を `Lost` で
        /// 呼ぶ（通知が先）。重ねて呼んだときは何もせず `Ok`。`LostState::lose` が `Err` を返したときは、
        /// それを `BackendFailure` にして返す。
        fn enter_lost(
            &self,
            reason: DeviceLostReason,
            op: &'static str,
        ) -> Result<(), ContractError> {
            let first = self
                .lost
                .lose(reason, &self.generation, &NEXT_GENERATION)
                .map_err(|_| ContractError::BackendFailure {
                    op,
                    backend: BACKEND,
                    detail: "device generation space is exhausted".into(),
                })?;
            if first {
                // 錠はどちらも放してある。掃き出しに渡す世代はここで読む。
                sweep_stale_table(
                    &self.submissions,
                    self.current_generation(),
                    |callback: Callback, state| callback(state),
                );
            }
            Ok(())
        }

        /// 試験専用。差し込んだエラーの値。無ければ `None`。差し込みの表の錠だけを取る。
        #[cfg(test)]
        fn injected_error_code(&self, buffer: &CommandBuffer) -> Option<isize> {
            self.injected_errors
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .find(|(held, _)| Retained::as_ptr(held) == Retained::as_ptr(buffer))
                .map(|(_, code)| *code)
        }

        /// 表の錠を取る。他のスレッドが panic して錠が汚れていても、表は壊れない更新だけなので中身を使う。
        fn lock_buffers(&self) -> MutexGuard<'_, Buffers> {
            self.buffers.lock().unwrap_or_else(|e| e.into_inner())
        }

        /// パイプラインの表の錠を取る。表は壊れない更新だけなので、汚れていても中身を使う。
        fn lock_pipelines(&self) -> MutexGuard<'_, Pipelines> {
            self.pipelines.lock().unwrap_or_else(|e| e.into_inner())
        }

        /// 投入済みの表の錠を取る。表は壊れない更新だけなので、汚れていても中身を使う。
        fn lock_submissions(&self) -> MutexGuard<'_, Submissions<Vec<CommandBuffer>>> {
            self.submissions.lock().unwrap_or_else(|e| e.into_inner())
        }

        /// 試験用の門の錠を取る。汚れていても中身を使う。錠の順は投入済みの表の錠の後、`commit_hold` の前。
        #[cfg(feature = "fault-injection")]
        fn lock_gate(&self) -> MutexGuard<'_, GateInner> {
            self.gate.lock().unwrap_or_else(|e| e.into_inner())
        }

        /// 積んだ門を全部開ける。`open_gate`・`Drop`・`Device::destroy` が呼ぶ。取る錠は門の錠だけ。
        #[cfg(feature = "fault-injection")]
        fn open_all_gates(&self) {
            open_gates(&mut self.lock_gate());
        }

        /// 記録を、バッファの確かめ・積み・確定・登録の順で投入し、通し番号の印を返す。
        ///
        /// `submit`・`submit_many` が共有する。`records` は記録先ごとの記録の列（渡した順）。
        /// バッファの表の錠を取ったまま、全記録のバッファ（dispatch の束縛、コピーの元と先、クリアの対象）が有効なことを
        /// 確かめ（外れれば `InvalidArgument` で command buffer も通し番号も作らない）、command buffer を 1 つ作り、
        /// 記録の順に、続く dispatch は compute encoder、続くコピー・クリアは blit encoder を 1 つ開いて積んで閉じ、確定し、
        /// 使う各バッファの使っている投入の組には、払い出した通し番号を確定の前に足す。記録がまったく無いときは encoder を開かず、
        /// 空の command buffer を確定する。
        /// 錠の順は バッファの表 -> パイプラインの表 -> 投入済みの表 -> 門（`fault-injection`）-> `commit_hold`。
        /// 錠の中の `commandBuffer()` は、キューの未完了の上限に当たると確定済みの仕事の進みを待つだけで戻る。
        /// 製品の経路では、確定していないコマンドバッファを錠の中で溜めない（溜めると戻らなくなる）。
        /// 試験ビルドだけ、`commit_or_hold` で確定を遅らせて溜めることがある（数個まで。上限には届かない）。
        fn commit_records(
            &self,
            generation: u64,
            records: Vec<Vec<EncoderRecord>>,
        ) -> Result<SubmitToken, ContractError> {
            let mut buffers = self.lock_buffers();
            let records: Vec<Vec<RecordSegment>> =
                records.into_iter().map(split_record_segments).collect();
            let current = self.current_generation();
            let lookup = |id: u64| buffers.map.get(&id).map(|entry| entry.generation);
            for segment in records.iter().flatten() {
                match segment {
                    RecordSegment::Compute(dispatches) => {
                        check_recorded_buffers(std::slice::from_ref(dispatches), lookup, current)?
                    }
                    RecordSegment::Transfer(transfers) => {
                        check_recorded_transfers(transfers, lookup, current)?
                    }
                }
            }
            // 任意の MSL がカーネルのアクセス範囲を保証されないまま走るのを防ぐ。記録を含む投入は、
            // 範囲の保証が入るまで製品のビルドでは何も積まず確定せずに拒む（fail-closed）。
            if !DISPATCH_EXECUTION_ENABLED && records.iter().any(|group| !group.is_empty()) {
                return Err(ContractError::Unsupported {
                    op: "submit",
                    backend: BackendKind::Metal,
                });
            }
            let touched_ids = touched_buffer_ids(&records);
            // encoder を開く前に、失敗しうる変換と表の引き直しを済ませる。
            let mut steps: Vec<Step> = Vec::new();
            {
                let pipelines = self.lock_pipelines();
                for segment in records.into_iter().flatten() {
                    match segment {
                        RecordSegment::Compute(dispatches) => {
                            let groups = prepare_groups(&buffers, &pipelines, vec![dispatches])?;
                            steps.push(Step::Compute(encode_plan(
                                groups,
                                |dispatch| dispatch.pipeline_id,
                                |dispatch| dispatch.threadgroup_indices.as_slice(),
                            )));
                        }
                        RecordSegment::Transfer(transfers) => {
                            steps.push(Step::Blit(prepare_transfers(&buffers, transfers)?));
                        }
                    }
                }
            }

            let mut subs = self.lock_submissions();
            subs.reclaim(|group| self.observe_group(group));
            // 回収で見つけたロストも照らす。
            if self.loss_seen.load(Ordering::Acquire) {
                drop(subs);
                drop(buffers);
                self.check_not_lost()?;
                return Err(ContractError::BackendFailure {
                    op: "submit",
                    backend: BACKEND,
                    detail: "device loss observed while reclaiming".into(),
                });
            }
            let sequence = subs.next_sequence;
            let next = sequence
                .checked_add(1)
                .ok_or_else(|| ContractError::BackendFailure {
                    op: "submit",
                    backend: BACKEND,
                    detail: "submission sequence space is exhausted".into(),
                })?;
            let buffer =
                self.queue
                    .commandBuffer()
                    .ok_or_else(|| ContractError::BackendFailure {
                        op: "submit",
                        backend: BACKEND,
                        detail: "commandBuffer returned None".into(),
                    })?;
            // 門が仕込まれていれば、どの encoder よりも前に門の待ちを積む。仕込みは確定の後に外す。
            #[cfg(feature = "fault-injection")]
            let mut gate = self.lock_gate();
            #[cfg(feature = "fault-injection")]
            let gate_wait = encode_gate_wait(&gate, &buffer)?;
            for step in steps {
                match step {
                    Step::Compute(runs) => {
                        for run in runs {
                            let Some(encoder) = buffer.computeCommandEncoder() else {
                                // 確定せずに落とす。通し番号も登録も進めない。
                                return Err(ContractError::BackendFailure {
                                    op: "submit",
                                    backend: BACKEND,
                                    detail: "computeCommandEncoder returned None".into(),
                                });
                            };
                            encode_run(&encoder, run);
                        }
                    }
                    Step::Blit(transfers) => {
                        let Some(encoder) = buffer.blitCommandEncoder() else {
                            // 確定せずに落とす。通し番号も登録も進めない。
                            return Err(ContractError::BackendFailure {
                                op: "submit",
                                backend: BACKEND,
                                detail: "blitCommandEncoder returned None".into(),
                            });
                        };
                        encode_transfers(&encoder, transfers);
                    }
                }
            }
            // 門の上限の見張りを始めてから確定する。始められなければ確定せず、仕込みも残す。
            #[cfg(feature = "fault-injection")]
            if let Some(value) = gate_wait {
                spawn_gate_expiry(&self.gate, value)?;
            }
            // 失敗しうる処理はここまで。確定の前に、投入済みの表と、使う各バッファの使っている投入の組へ登録する。
            // ここより前で戻ったときは何も確定しておらず、登録も通し番号も進めていない。確定していない列は
            // 終わっていないとして扱われるので、登録と確定の間に「使っていない」と答えることは無い。
            subs.next_sequence = next;
            subs.pending.insert(sequence, vec![buffer.clone()]);
            for id in touched_ids {
                if let Some(entry) = buffers.map.get_mut(&id) {
                    entry
                        .in_flight
                        .add(sequence, |used| subs.is_finished(used, group_state));
                }
            }
            #[cfg(not(test))]
            buffer.commit();
            #[cfg(test)]
            self.commit_or_hold(&buffer);
            #[cfg(feature = "fault-injection")]
            if let Some(value) = gate_wait {
                gate.values.issue(value);
            }
            #[cfg(feature = "fault-injection")]
            drop(gate);
            Ok(SubmitToken::__backend_new(generation, sequence, self.id))
        }

        /// device を組み立てる。`request_with` と試験が共有する。
        fn new(
            id: u64,
            generation: u64,
            adapter_name: String,
            limits: LimitsTable,
            device: Retained<ProtocolObject<dyn MTLDevice>>,
            queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
        ) -> Self {
            let (query_support, timestamp_counter_set) =
                capture_query_support(&MetalQueryProbe(&device));
            Self {
                id,
                generation: AtomicU64::new(generation),
                lost: super::LostState::default(),
                loss_seen: AtomicBool::new(false),
                validation: ValidationReporter::new(),
                ownership: DeviceOwnership::ProductIndependent,
                adapter_name,
                limits,
                capabilities: Some(capture_capabilities(&device)),
                device,
                queue,
                buffers: Mutex::new(Buffers {
                    next_id: 1,
                    map: HashMap::new(),
                    next_slot: 1,
                    pool: SizePool::new(),
                    pending: PendingReleases::new(),
                }),
                pipelines: Mutex::new(Pipelines {
                    next_id: AtomicU64::new(1),
                    map: HashMap::new(),
                    #[cfg(feature = "graphics")]
                    render: HashMap::new(),
                }),
                open: Arc::new(OpenEncoders::new()),
                submissions: Mutex::new(Submissions::new()),
                query_support,
                timestamp_counter_set,
                query_sets: Mutex::new(QuerySetTable::new()),
                #[cfg(feature = "graphics")]
                graphics_enabled: false,
                #[cfg(feature = "graphics")]
                targets: Mutex::new(TargetTable::new()),
                #[cfg(feature = "graphics")]
                render_encoders: Mutex::new(TargetTable::new()),
                #[cfg(feature = "graphics")]
                textures: Mutex::new(TargetTable::new()),
                #[cfg(test)]
                commit_hold: Mutex::new(None),
                #[cfg(test)]
                native_allocation_calls: AtomicU64::new(0),
                #[cfg(all(test, feature = "graphics"))]
                target_creation: TargetCreationProbe::default(),
                #[cfg(feature = "fault-injection")]
                gate: Arc::new(Mutex::new(GateInner::default())),
                #[cfg(test)]
                injected_errors: Mutex::new(Vec::new()),
            }
        }

        /// 試験専用。確定を遅らせる状態なら溜め、そうでなければ確定する。`commit_records` から投入の錠の中で呼ぶ。
        ///
        /// 錠の順は 投入の錠 -> `commit_hold` の錠。`release_held_commits` は `commit_hold` の錠だけを取る。
        #[cfg(test)]
        fn commit_or_hold(&self, buffer: &CommandBuffer) {
            let mut hold = self.commit_hold.lock().unwrap_or_else(|e| e.into_inner());
            match hold.as_mut() {
                Some(held) => held.push(buffer.clone()),
                None => buffer.commit(),
            }
        }

        /// 試験専用。以後の投入の確定を遅らせる。
        #[cfg(test)]
        fn hold_commits(&self) {
            let mut hold = self.commit_hold.lock().unwrap_or_else(|e| e.into_inner());
            hold.get_or_insert_with(Vec::new);
        }

        /// 試験専用。確定を遅らせる状態をやめ、溜めたコマンドバッファを投入順に確定する。何度呼んでもよい。
        #[cfg(test)]
        fn release_held_commits(&self) -> Vec<CommandBuffer> {
            let held = self
                .commit_hold
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            let held: Vec<CommandBuffer> = held.into_iter().flatten().collect();
            for buffer in &held {
                buffer.commit();
            }
            held
        }

        /// 登録済みの callback のうち終端になったものを、呼び出し元のスレッドで 1 回ずつ呼ぶ。
        ///
        /// `generation` は呼び出した操作が読んだ今の世代。世代がこれと違う登録は、列の状態に関わらず `Lost` で呼ぶ。
        ///
        /// `submit`・`submit_many`・`poll`・`poll_ex`・`wait_blocking`・`allocate` の中で呼ぶ駆動点。本体は `drive_table_with`。
        ///
        /// 回収はロストの印を立てる分類（`observe_group`）で行う。分類のあと、取り出した callback を呼ぶ前に
        /// `enter_observed_loss` を呼び、印があればロストへ移す。戻り値が無いので、`enter_observed_loss` の `Err` は
        /// ここでは捨てる。
        fn drive_callbacks(&self, generation: u64) {
            drive_table_with(
                &self.submissions,
                generation,
                || self.current_generation(),
                |group: &Vec<CommandBuffer>| self.observe_group(group),
                // 分類で見つけたロストを、callback を呼ぶ前に世代へ反映する（錠は放してある）。
                || {
                    let _ = self.enter_observed_loss();
                },
                |callback: Callback, state| callback(state),
            );
        }

        /// 駆動してから、照合と払い出しに使う今の世代を返す（理由は `driven_generation`）。
        fn drive_and_generation(&self) -> u64 {
            driven_generation(
                |generation| self.drive_callbacks(generation),
                || self.current_generation(),
            )
        }

        /// 対象の列の完了を呼び出し元のスレッドで待ち、その後の `poll` の値を返す。`wait_blocking(None)` が使う。
        ///
        /// 列を clone して表の錠を放してから待つ。待つ間も同じ錠を取る `poll`・`submit` を妨げない（錠を握ったまま待たない）。
        #[cfg(feature = "native-blocking-wait")]
        fn wait_for_completion(&self, token: SubmitToken, record_timing: bool) -> CompletionState {
            // 列は回収の前に取る（完了済みで先頭の列は回収で表から外れ、時刻を読めなくなる）。
            let group = {
                let mut subs = self.lock_submissions();
                let group = subs.pending.get(&token.sequence).cloned();
                subs.reclaim(|group| self.observe_group(group));
                group
            };
            if let Some(group) = &group {
                for buffer in group {
                    buffer.waitUntilCompleted();
                }
            }
            // 時刻を書くのは `wait_blocking(None)` だけ（書くかどうかは `complete_wait` が決める）。
            let span = group
                .as_ref()
                .filter(|group| group_state(group) == GroupState::Completed)
                .and_then(|group| {
                    span_of(
                        group
                            .iter()
                            .map(|buffer| (buffer.GPUStartTime(), buffer.GPUEndTime())),
                    )
                });
            self.lock_submissions()
                .complete_wait(token.sequence, span, record_timing);
            self.poll(token)
        }

        /// 試験専用。投入に成功した回数の通算。
        #[cfg(test)]
        fn test_submitted_count(&self) -> u64 {
            self.lock_submissions().next_sequence - 1
        }

        /// 試験専用。再利用の一覧から取り出した回数の通算。
        #[cfg(test)]
        fn test_pool_reuse_count(&self) -> u64 {
            self.lock_buffers().pool.reuse_count
        }

        /// 試験専用。取り出した slot が直前に一覧へ入れた slot と一致した回数の通算。
        #[cfg(test)]
        fn test_pool_slot_match_count(&self) -> u64 {
            self.lock_buffers().pool.slot_match_count
        }

        /// 試験専用。再利用の一覧にあるバッファの数。
        #[cfg(test)]
        fn test_pool_len(&self) -> usize {
            self.lock_buffers().pool.entries
        }

        /// 試験専用。解放の保留の一覧にあるバッファの数。
        #[cfg(test)]
        fn test_pending_release_count(&self) -> usize {
            self.lock_buffers().pending.len()
        }

        /// 試験専用。`allocate` が Metal の確保 API を呼んだ回数の通算。
        #[cfg(test)]
        fn test_native_allocation_calls(&self) -> u64 {
            self.native_allocation_calls.load(Ordering::SeqCst)
        }

        /// 試験専用。ハンドルが指す表のバッファの slot。表に無ければ `None`。
        #[cfg(test)]
        fn test_slot_of(&self, handle: &BufferHandle) -> Option<u64> {
            self.lock_buffers()
                .map
                .get(&handle.__backend_id())
                .map(|entry| entry.slot)
        }

        /// 試験専用。開いている記録先の数。
        #[cfg(test)]
        fn test_open_encoder_count(&self) -> usize {
            self.open.lock().len()
        }

        /// 表から外したバッファを全バイト 0 にしてから再利用の一覧へ回す。受け入れられなかったものは解放する。
        ///
        /// どの錠も持たない所から呼ぶ（一覧の検査と入れる処理が、表の錠を取り直す）。
        fn retire_entry(&self, entry: BufferEntry) {
            // 一覧の分類は、ハンドルの申告ではなく Metal のバッファの実際の長さで決める。
            let Ok(byte_len) = u64::try_from(entry.buffer.length()) else {
                return;
            };
            // 表から外したので、このバッファはどのハンドルからも到達できない。ゼロ化は錠の外で行う。
            let rejected = retire(
                byte_len,
                entry,
                |len| self.lock_buffers().pool.would_accept(len),
                zero_fill,
                |entry| {
                    let BufferEntry {
                        buffer,
                        slot,
                        generation,
                        in_flight,
                        usage,
                        allocation_len,
                    } = entry;
                    self.lock_buffers()
                        .pool
                        .put(byte_len, slot, buffer)
                        .map(|buffer| BufferEntry {
                            buffer,
                            slot,
                            generation,
                            in_flight,
                            usage,
                            allocation_len,
                        })
                },
            );
            // 錠を放してから落とす。Metal のバッファの解放を錠の中で行わない。
            drop(rejected);
        }

        /// 解放の保留の一覧から、使った投入が全部終わったバッファを外し、ゼロ化して再利用の一覧へ回す。
        ///
        /// 駆動する呼び出し（`submit`・`submit_many`・`allocate`・`poll`・`poll_ex`）が呼ぶ。`poll`・`poll_ex` は先頭で呼び、ロストの後も回収する。`wait_blocking` は
        /// どの経路も最後に `poll` を通るので、そこで回収される。投入済みの表の錠を持った所からは呼ばない。
        fn release_finished(&self) {
            let finished = {
                let mut buffers = self.lock_buffers();
                let subs = self.lock_submissions();
                buffers
                    .pending
                    .take_finished(|sequence| subs.is_finished(sequence, group_state))
            };
            for entry in finished {
                self.retire_entry(entry);
            }
            let released = {
                let mut sets = self.lock_query_sets();
                let subs = self.lock_submissions();
                sets.take_finished(|sequence| subs.is_finished(sequence, group_state))
            };
            drop(released);
        }

        /// 使った投入が 1 つでも終わっていないバッファの読み書きを `InvalidArgument` で拒む。
        ///
        /// 表の錠を持った所（`with_buffer` の `f` の中）から呼ぶ。投入済みの表の錠は判定の間だけ持つ。
        fn check_not_in_use(&self, entry: &BufferEntry) -> Result<(), ContractError> {
            let subs = self.lock_submissions();
            if entry
                .in_flight
                .in_use(|used| subs.is_finished(used, group_state))
            {
                return Err(ContractError::InvalidArgument(
                    "buffer is in use by an unfinished submission".into(),
                ));
            }
            Ok(())
        }

        /// 記録先がこの device の開いている表にあることを確かめる。無ければ（0 を含む）`InvalidArgument`。
        fn ensure_encoder_open(&self, encoder: &CommandEncoder) -> Result<(), ContractError> {
            if self.open.is_open(encoder.__backend_id()) {
                Ok(())
            } else {
                Err(ContractError::InvalidArgument(
                    "encoder is not open on this device".into(),
                ))
            }
        }

        /// ハンドル 1 本について、記録の時点の照らしに渡す事実を表から引く。表は変えない。
        fn transfer_operand(&self, buffers: &Buffers, handle: &BufferHandle) -> TransferOperand {
            let entry = buffers.map.get(&handle.__backend_id()).map(|entry| {
                let allocation_len = entry.allocation_len;
                TransferEntry {
                    buffer_id: handle.__backend_id(),
                    generation: handle.__backend_generation(),
                    generation_matches: handle.__backend_generation() == self.current_generation(),
                    size_matches: handle.size() == allocation_len,
                    usage: entry.usage,
                    allocation_len,
                }
            });
            TransferOperand {
                same_device: handle.__backend_device_id() == self.id,
                entry,
            }
        }

        /// ハンドルを照合し、この device のバッファの表の項目を `&mut` で借りて `f` を呼ぶ。`f` の間は表の錠を持つ。
        ///
        /// 照合の順は、払い出し元の device の識別子（違えば `DeviceMismatch`）、表にある識別子、
        /// 世代の一致（表に無い・世代が違うものは偽造として `InvalidArgument`）。
        fn with_buffer<R>(
            &self,
            handle: &BufferHandle,
            f: impl FnOnce(&mut BufferEntry) -> Result<R, ContractError>,
        ) -> Result<R, ContractError> {
            if handle.__backend_device_id() != self.id {
                return Err(ContractError::DeviceMismatch);
            }
            let mut buffers = self.lock_buffers();
            let Some(entry) = buffers.map.get_mut(&handle.__backend_id()) else {
                return Err(ContractError::InvalidArgument(
                    "buffer handle is not in this device's table".into(),
                ));
            };
            if handle.__backend_generation() != self.current_generation() {
                return Err(ContractError::InvalidArgument(
                    "buffer handle generation does not match this device".into(),
                ));
            }
            f(entry)
        }

        /// 用途・使用中・範囲を照らしてから `[offset, offset + len)` を読み出す。`download_*` が共有する。
        ///
        /// 用途は確保のときに記録した値で判定する（`ReadbackSource`）。`op` は拒否の文言に入る操作の名前。
        fn read_range(
            &self,
            op: &'static str,
            src: &BufferHandle,
            src_offset: u64,
            byte_len: u64,
        ) -> Result<Vec<u8>, ContractError> {
            self.check_not_lost()?;
            self.with_buffer(src, |entry| {
                let buffer = &entry.buffer;
                // 用途・使用中・範囲の順に照らす。使用中の判定は用途を通ったときだけ呼ぶ。
                // 範囲は `host_range` が検査と `usize` への変換を行う。
                let (offset, len) = usage_access_range(
                    op,
                    UsageRole::ReadbackSource,
                    entry.usage,
                    || self.check_not_in_use(entry).is_err(),
                    src_offset,
                    byte_len,
                    entry.allocation_len,
                )?;
                // 確保できなければ abort せず `AllocationFailed` で返す。
                let mut out: Vec<u8> = Vec::new();
                out.try_reserve_exact(len)
                    .map_err(|_| ContractError::AllocationFailed {
                        requested_bytes: byte_len,
                    })?;
                out.resize(len, 0);
                if len > 0 {
                    let base = buffer.contents().as_ptr().cast::<u8>().cast_const();
                    // SAFETY: バッファは shared の storage なので `contents()` は CPU から読める
                    // `buffer.length()` バイトの領域を指す。範囲は `entry.allocation_len` に照らして
                    // `host_range`（`validate_buffer_range` を呼ぶ）が `offset + len <= allocation_len` を保証する。
                    // 新規の確保では `allocation_len` は `newBufferWithLength_options` に渡した長さで、
                    // Metal はその長さ以上のバッファを返す。再利用は実際の長さを鍵にして同じ長さの項目だけを
                    // 返すので、`allocation_len` は `length()` を超えない。よって `offset + len <= length()`。
                    // GPU の書き込みと重ならないことは、
                    // このバッファを使った投入がすべて完了していることを、表の錠と投入の錠の中で
                    // `check_not_in_use` が確かめてからコピーすることに根拠を置く。
                    // `with_buffer` が表の錠を持ったまま
                    // `f` を呼ぶため、コピーの間は `free` でバッファが落ちない。`out` は新しく確保した
                    // `len` バイトの領域で、Metal の領域とは重ならない。
                    unsafe {
                        core::ptr::copy_nonoverlapping(base.add(offset), out.as_mut_ptr(), len);
                    }
                }
                Ok(out)
            })
        }
    }

    impl Drop for MetalDevice {
        /// 開いている記録先の記録を投入せずに捨て、投入済みの列を登録の有無に関わらず全部待つ。
        /// `fault-injection` のビルドでは、待つ前に試験用の門を全部開ける。
        ///
        /// そのあと残りの callback を `poll` と同じ判定の値で 1 回ずつ呼び、最後に欄を解放する。
        /// ロストの通知は呼ばない。待ちに上限は無く、確定済みの command buffer が終わるまで戻らない。
        /// callback の panic は捨てる。本体は `finish_all`。
        fn drop(&mut self) {
            // 積んだ門を先に開ける（門の上限まで待たないため）。
            #[cfg(feature = "fault-injection")]
            self.open_all_gates();
            // 溜めた確定を先に流す（確定されない列を待たないため）。
            #[cfg(test)]
            self.release_held_commits();
            // 開いたままの描画の encoder は、閉じてから手放す。
            #[cfg(feature = "graphics")]
            {
                let table = self
                    .render_encoders
                    .get_mut()
                    .unwrap_or_else(|e| e.into_inner());
                for (_, recording) in table.map.drain() {
                    recording.encoder.endEncoding();
                }
            }
            self.open.discard_all();
            let generation = self.generation.load(Ordering::Acquire);
            let subs = self
                .submissions
                .get_mut()
                .unwrap_or_else(|e| e.into_inner());
            finish_all(
                subs,
                generation,
                |group| {
                    for buffer in group {
                        buffer.waitUntilCompleted();
                    }
                },
                group_state,
                |callback: Callback, state| callback(state),
            );
        }
    }

    /// device が満たす Apple の GPU family の最も高い世代を問い合わせる。`MetalDevice::new` が 1 回だけ呼ぶ。
    fn capture_capabilities(device: &ProtocolObject<dyn MTLDevice>) -> MetalCapabilitySnapshot {
        capture_with_no_above(device, None)
    }

    /// `capture_capabilities` の本体。`no_above` が `Some(c)` なら、世代が `c` より高い family の
    /// `supportsFamily` を呼ばずに `NO` と答える（`request_with` の `Faults` の差し込みが渡す）。
    fn capture_with_no_above(
        device: &ProtocolObject<dyn MTLDevice>,
        no_above: Option<u8>,
    ) -> MetalCapabilitySnapshot {
        /// 世代 1〜9 の Apple の GPU family（添字は世代から 1 を引いた値）。
        const APPLE_FAMILIES: [MTLGPUFamily; 9] = [
            MTLGPUFamily::Apple1,
            MTLGPUFamily::Apple2,
            MTLGPUFamily::Apple3,
            MTLGPUFamily::Apple4,
            MTLGPUFamily::Apple5,
            MTLGPUFamily::Apple6,
            MTLGPUFamily::Apple7,
            MTLGPUFamily::Apple8,
            MTLGPUFamily::Apple9,
        ];
        let apple_family = highest_apple_family(no_above, |generation| {
            APPLE_FAMILIES
                .get(usize::from(generation).wrapping_sub(1))
                .is_some_and(|&family| device.supportsFamily(family))
        });
        MetalCapabilitySnapshot { apple_family }
    }

    impl Capabilities for MetalDevice {
        /// 捕捉した能力の判定の材料と表から決める。下位の API を呼ばない。
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            metal_capability_of(self.capabilities.as_ref(), feature).level
        }

        fn limits(&self) -> &LimitsTable {
            &self.limits
        }

        /// 捕捉した能力の判定の材料と表から決める。表に行の無い機能 ID は `UNLISTED_FEATURE_QUERY`。
        fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
            metal_capability_of(self.capabilities.as_ref(), feature)
        }
    }

    /// 模擬のロストと試験用の門を持つ故障の差し込みの口。実際の故障ではない。
    ///
    /// `simulate_runtime_error`・`simulate_validation_report` は既定の本体のまま（`UnsupportedExtensionDefault`）。
    /// ロストの後の操作の拒否は `Device` の各操作の先頭の `check_not_lost` が持つ。
    #[cfg(feature = "fault-injection")]
    impl FaultHooks for MetalDevice {
        /// 1 回目は理由を記録し、世代を取り直し、登録されたコールバックを錠の外で 1 回呼ぶ。2 回目以降は何もせず `Ok`。
        /// 世代の源が尽きていたら、状態を変えずに `BackendFailure` を返す。
        fn simulate_device_lost(&self, reason: DeviceLostReason) -> Result<(), ContractError> {
            // device のロストのコールバックの後に、世代の古い完了の callback を `Lost` で 1 回ずつ呼ぶ（本体は `enter_lost`）。
            self.enter_lost(reason, "simulate_device_lost")
        }

        /// 次に確定する投入の先頭に積む門を仕込む。仕込み済みなら何もしない。
        ///
        /// 門の共有の event は最初の呼び出しで作る。作れなければ状態を変えずに `BackendFailure` を返す。
        /// 積んだ門は `open_gate` か、積んでから `GATE_EXPIRY` が過ぎると開く。
        fn arm_gate(&self) -> Result<(), ContractError> {
            let mut inner = self.lock_gate();
            if inner.event.is_none() {
                let event =
                    self.device
                        .newSharedEvent()
                        .ok_or_else(|| ContractError::BackendFailure {
                            op: "arm_gate",
                            backend: BACKEND,
                            detail: "newSharedEvent returned None".into(),
                        })?;
                inner.event = Some(event);
            }
            inner.values.arm();
            Ok(())
        }

        /// 仕込みを外し、積んだ門を全部開ける。何度呼んでもよい。常に `Ok`。
        fn open_gate(&self) -> Result<(), ContractError> {
            self.open_all_gates();
            Ok(())
        }
    }

    /// ロストの通知先の登録。登録済みなら上書きし、ロストの後の登録は保持するだけで呼ばない。
    #[cfg(feature = "fault-injection")]
    impl DeviceLostNotify for MetalDevice {
        fn set_lost_callback(&self, callback: LostCallback) {
            self.lost.set_callback(callback);
        }
    }

    /// 検証の報告の受け口の登録を受け付けて保持し、登録済みなら置き換える。
    /// この背後実装は報告を出さないので、登録した関数は呼ばれない（TASK-595）。
    impl ValidationIntake for MetalDevice {
        fn set_validation_callback(&self, callback: ValidationCallback) {
            self.validation.set_callback(callback);
        }
    }

    impl Device for MetalDevice {
        fn backend(&self) -> BackendKind {
            BACKEND
        }

        fn ownership(&self) -> &DeviceOwnership {
            &self.ownership
        }

        fn generation(&self) -> u64 {
            self.current_generation()
        }

        #[cfg(feature = "fault-injection")]
        fn fault_hooks(&self) -> Option<&dyn FaultHooks> {
            Some(self)
        }

        #[cfg(feature = "artifact-inspection")]
        fn artifact_hooks(&self) -> Option<&dyn ArtifactHooks> {
            Some(self)
        }

        /// テクスチャを作る操作の実装（この型自身）を返す。プロファイルによらない（TASK-385 のポインタ）。
        #[cfg(feature = "graphics")]
        fn textures(&self) -> Option<&dyn TextureOps> {
            Some(self)
        }

        /// `create_pipeline` を持つ `ComputeOps` の実装（この型自身）を返す（TASK-2956 のポインタ）。
        fn compute(&self) -> Option<&dyn ComputeOps> {
            Some(self)
        }

        /// 問合せの組を作る操作の実装（この型自身）を返す。プロファイルによらない（TASK-609 のポインタ）。
        fn query_sets(&self) -> Option<&dyn QuerySetOps> {
            Some(self)
        }

        /// `Profile::Graphics` で作った device だけが描画の口（この型自身）を返す（TASK-377 のポインタ）。
        #[cfg(feature = "graphics")]
        fn graphics(&self) -> Option<&dyn GraphicsOps> {
            self.graphics_enabled.then_some(self as &dyn GraphicsOps)
        }

        fn memory(&self) -> &dyn MemoryOps {
            self
        }

        fn queue(&self) -> &dyn CommandQueue {
            self
        }

        fn diagnostics(&self) -> DeviceDiagnostics {
            DeviceDiagnostics {
                adapter_name: self.adapter_name.clone(),
                backend_name: BACKEND_NAME,
            }
        }

        /// 登録済みの完了の callback を待たずに `Lost` で呼び切り、投入済みの列を全部待つ。
        /// `fault-injection` のビルドでは、待つ前に試験用の門を全部開ける。
        ///
        /// `fault-injection` のビルドではロストの通知を `Destroyed` で 1 回呼んでから解放する。
        /// callback と通知先の最初の panic は、解放の後に再送出する。本体は `destroy_in_order`。
        fn destroy(self: Box<Self>) {
            let flush = |d: &Self| {
                let ready = d.lock_submissions().take_all_lost();
                run_callbacks(
                    ready,
                    || d.current_generation(),
                    |callback: Callback, state| callback(state),
                )
            };
            let wait = |d: &Self| {
                #[cfg(feature = "fault-injection")]
                d.open_all_gates();
                #[cfg(test)]
                d.release_held_commits();
                d.lock_submissions().wait_pending(|group| {
                    for buffer in group {
                        buffer.waitUntilCompleted();
                    }
                });
            };
            #[cfg(feature = "fault-injection")]
            let notify = |d: &Self| {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    d.lost.lose(
                        fandhe_silicon_core::error::DeviceLostReason::Destroyed,
                        &d.generation,
                        &NEXT_GENERATION,
                    )
                }))
                .err()
            };
            #[cfg(not(feature = "fault-injection"))]
            let notify = |_: &Self| None;
            if let Some(payload) = destroy_in_order(*self, flush, wait, notify, drop) {
                std::panic::resume_unwind(payload);
            }
        }
    }

    impl CommandQueue for MetalDevice {
        /// 記録先の識別子と空の記録の列だけを作る。コマンドバッファは作らず、何も投入しない。
        ///
        /// 識別子はプロセス全体の通し番号で、この device の開いている表に入れる。
        /// 投入せずに破棄すると hook が、積んだ記録ごと表から外す。
        fn create_encoder(&self) -> CommandEncoder {
            let closer: Arc<dyn __BackendSharedEncoderCloser> = self.open.clone();
            match __backend_next_encoder_id() {
                Some(id) => {
                    self.open.lock().insert(id, Vec::new());
                    CommandEncoder::__backend_new_shared(id, closer)
                }
                // 通し番号が尽きた場合の id 0 は集合に入れない。投入は `InvalidArgument` で拒まれる。
                None => CommandEncoder::__backend_new_shared(0, closer),
            }
        }

        /// 記録先に積んだ記録を、コマンドバッファ 1 つの compute encoder と blit encoder に積んで確定する。
        ///
        /// 空でない `wait` は何も投入せず `Unsupported`。記録先がこの device の開いている表に無ければ
        /// `InvalidArgument`（別の device の記録先を含む）で、何も投入しない。記録先は取り出した時点で消費され、
        /// 記録したバッファが投入の前に解放されていた場合（COMP-39）も `InvalidArgument` で、何も積まず通し番号も払い出さない。
        /// 使う各バッファの使っている投入の組に、払い出した通し番号を足す。記録が無いときは空のコマンドバッファを確定する。
        fn submit(
            &self,
            mut commands: CommandEncoder,
            wait: &[ImportedSemaphoreHandle],
        ) -> Result<SubmitToken, ContractError> {
            self.check_not_lost()?;
            // 駆動は利用者の callback を呼ぶので、再入のロストで世代が動き得る。払い出しの世代は駆動の後に読む。
            let generation = self.drive_and_generation();
            self.check_not_lost()?;
            self.release_finished();
            precheck_submit(wait)?;
            let records = self.open.claim(&[commands.__backend_id()])?;
            commands.__backend_disarm_closer();
            self.commit_records(generation, records)
        }

        /// 複数の記録先を 1 回で投入し、1 つの印を返す。
        ///
        /// 順は、`after` の照合（別 device は `DeviceMismatch`、世代違いは `DeviceLost`）、
        /// 空の列（`InvalidArgument`）、`wait`（`Unsupported`）、記録先の所属（`InvalidArgument`）、
        /// 記録したバッファ（束縛、コピーの元と先、クリアの対象）の確かめ（`InvalidArgument`）。検査に当たると何も投入しない。
        /// コマンドバッファは 1 つで、記録のある記録先ごとに、記録の順に compute encoder と blit encoder を渡した順に積む（記録の無い記録先は開かない）。
        /// `after` は照合だけで、追加の待ちは入れない。投入が印の順に終わることは前提にせず、使用中の判定はバッファごとに行う。
        fn submit_many(
            &self,
            mut commands: Vec<CommandEncoder>,
            after: &[SubmitToken],
            wait: &[ImportedSemaphoreHandle],
        ) -> Result<SubmitToken, ContractError> {
            self.check_not_lost()?;
            // 駆動は利用者の callback を呼ぶので、再入のロストで世代が動き得る。
            // `after` の照合と印の払い出しには、駆動の後に読んだ同じ値を使う。
            let generation = self.drive_and_generation();
            self.check_not_lost()?;
            self.release_finished();
            precheck_submit_many(commands.len(), after, wait, self.id, generation)?;
            let ids: Vec<u64> = commands.iter().map(CommandEncoder::__backend_id).collect();
            let records = self.open.claim(&ids)?;
            for command in &mut commands {
                command.__backend_disarm_closer();
            }
            self.commit_records(generation, records)
        }

        /// 列の全部が完了なら `Complete`、どれかが `Error` なら `Lost`、他は `Pending`。
        ///
        /// 別 device の印・世代違いの印は `Lost`。回収済みの番号は watermark と失敗の集合で答える。
        ///
        /// 回収のあとで、終端になった登録済みの callback を呼ぶ（呼び出しが戻る前、このスレッドで）。
        fn poll(&self, token: SubmitToken) -> CompletionState {
            // ロストの後も、ロストの前に保留した解放を回収するため、ロストの照らしより先に回収する（TASK-322）。
            self.release_finished();
            if self.check_not_lost().is_err() {
                return CompletionState::Lost;
            }
            let generation = self.current_generation();
            if check_token_owner(&token, self.id, generation).is_err() {
                return CompletionState::Lost;
            }
            let state = {
                let mut subs = self.lock_submissions();
                subs.reclaim_and_state_of(token.sequence, |group| self.observe_group(group))
            };
            // ロストの照らし（`check_not_lost`）。
            if self.check_not_lost().is_err() {
                return CompletionState::Lost;
            }
            self.drive_callbacks(generation);
            // 駆動の分類で見つけたロストも照らす。
            if self.check_not_lost().is_err() {
                return CompletionState::Lost;
            }
            state
        }

        /// `poll` の詳しい版。未完了は `Pending`、完了は `Complete`、`Error` で終わった列は `RuntimeError`。
        ///
        /// 別 device の印・世代違いの印は `poll` と同じく `Lost`。払い出していない番号（0 を含む）は `Unknown`。
        /// 回収済みの番号は watermark と失敗の集合で答える（失敗した投入を `Complete` とは返さない）。
        /// `poll` は失敗した列と払い出していない番号を `Lost` とし、`poll_ex` はこれを `RuntimeError`・`Unknown` に分ける。
        /// `Pending`・`Complete` は `poll` と同じ。
        ///
        /// 回収のあとで、終端になった登録済みの callback を呼ぶ（`poll` と同じく、錠を放してからこのスレッドで）。
        fn poll_ex(&self, token: SubmitToken) -> CompletionStateEx {
            // ロストの後も、ロストの前に保留した解放を回収するため、ロストの照らしより先に回収する（TASK-322）。
            self.release_finished();
            if self.check_not_lost().is_err() {
                return CompletionStateEx::Lost;
            }
            let generation = self.current_generation();
            if check_token_owner(&token, self.id, generation).is_err() {
                return CompletionStateEx::Lost;
            }
            let state = {
                let mut subs = self.lock_submissions();
                subs.reclaim_and_state_ex_of(token.sequence, |group| self.observe_group(group))
            };
            // ロストの照らし（`check_not_lost`）。
            if self.check_not_lost().is_err() {
                return CompletionStateEx::Lost;
            }
            self.drive_callbacks(generation);
            // 駆動の分類で見つけたロストも照らす。
            if self.check_not_lost().is_err() {
                return CompletionStateEx::Lost;
            }
            state
        }

        /// 終端の状態（`Complete` か `Lost`）で `callback` をちょうど 1 回呼ぶ。`Pending` は渡さない。待たず、ブロックしない。
        ///
        /// 別 device の印・世代違いの印・表に無い番号・回収済みの番号は、登録の呼び出しの中でその場で呼ぶ。
        /// 未完了なら登録して戻り、`submit`・`submit_many`・`poll`・`poll_ex`・`wait_blocking`・`allocate` の
        /// どれかの中で終端になったと分かった時に、その呼び出しを行ったスレッドで呼ぶ（待ちのスレッドも完了ハンドラも使わない）。
        /// 登録は回収せず、ほかの登録済みの callback も呼ばない。callback は錠の外で呼ぶ。
        ///
        /// # 注意
        ///
        /// 上の駆動する呼び出し以外（`upload`・`download_*`・`free` など）では callback を呼ばない。
        /// 呼ばれるには駆動する呼び出しを続ける必要がある。駆動しなければ、`MetalDevice` を落とすまで残る
        /// （落とすときに、その列の完了を待ってから 1 回呼ぶ。待ちに上限は無い）。
        ///
        /// callback の panic は、駆動した呼び出し（`submit` 系・`allocate`・`poll`・`wait_blocking`）から伝わる。
        /// そのとき `submit` 系に渡した `CommandEncoder` は閉じられて戻らず、`wait_blocking` は結果を返さずに巻き戻る。
        /// 登録の呼び出しの中でその場で呼んだ callback の panic は、`on_complete` 自身から伝わる。
        /// その場で呼ぶときも錠の外で呼ぶので、表の錠は毒化せず、そのあとも登録・駆動を続けられる。
        /// これは利用者の callback の panic を伝えるもので、この背後実装自身は panic しない。
        /// 残りの callback は panic のあとでも呼び切る。2 個目以降の panic の中身の `Drop` が panic しても、そこで止めずに呼び切る。
        /// `Drop` の中の callback の panic と、その中身の破棄の panic は捨てる。
        fn on_complete(
            &self,
            token: SubmitToken,
            callback: Box<dyn FnOnce(CompletionState) + Send>,
        ) {
            let call = |callback: Callback, state| callback(state);
            if check_token_owner(&token, self.id, self.current_generation()).is_err() {
                call(callback, CompletionState::Lost);
                return;
            }
            // 登録に token の世代を持たせる。ロストと重なって掃き出しをすり抜けても、駆動が `Lost` で呼ぶ。
            register_table(
                &self.submissions,
                token.sequence,
                token.generation,
                || self.current_generation(),
                callback,
                group_state,
                call,
            );
        }

        /// 完了まで待つ。`None` はコマンドバッファの完了を待ち、`Some` は 1 ms 間隔で `poll` を確かめる。
        ///
        /// 待つ間は表の錠を持たない。失敗した投入は `BackendFailure`。別 device の印は `DeviceMismatch`、世代違いは `DeviceLost`。
        /// この device の `submit` が返していない番号（0 を含む）は、`timeout` によらず待たずに `InvalidArgument` を返し、
        /// 投入済みの表を変えない。照らす順は、ロスト、印の持ち主と世代、返していない番号の順。
        #[cfg(feature = "native-blocking-wait")]
        fn wait_blocking(
            &self,
            token: SubmitToken,
            timeout: Option<std::time::Duration>,
        ) -> Result<(), ContractError> {
            self.check_not_lost()?;
            check_token_owner(&token, self.id, self.current_generation())?;
            let unissued = self.lock_submissions().unissued_last(token.sequence);
            if let Some(last) = unissued {
                return Err(unissued_wait_error(token.sequence, last));
            }
            match timeout {
                None => {
                    let done = self.wait_for_completion(token, true);
                    // ロストの照らし（`check_not_lost`）。
                    self.check_not_lost()?;
                    wait_result(done)
                }
                Some(limit) => {
                    let started = std::time::Instant::now();
                    loop {
                        match self.poll(token) {
                            CompletionState::Pending => {}
                            done => {
                                self.check_not_lost()?;
                                return wait_result(done);
                            }
                        }
                        let elapsed = started.elapsed();
                        if elapsed >= limit {
                            return Err(ContractError::Timeout);
                        }
                        std::thread::sleep(
                            (limit - elapsed).min(std::time::Duration::from_millis(1)),
                        );
                    }
                }
            }
        }

        /// 投入の GPU 側の開始・終了時刻（秒）。読み取り専用で、回収も `on_complete` の駆動も状態の変更もしない。
        ///
        /// 時刻は、feature `native-blocking-wait` の `wait_blocking(token, None)` が完了を検出した時にだけ device の表へ書かれる
        /// （`poll`・`poll_ex`・`submit` の回収と、期限付きの待ちは書かない）。表の上限は 1,024 件で、
        /// 超えたら通し番号の最も小さいものから捨てる。返す値:
        ///
        /// - `Available`: 表に時刻がある。開始は列のコマンドバッファの最小、終了は最大で、終了は開始以上。差分は呼び出し側で取る
        /// - `Pending`: 投入済みで未完了
        /// - `Reclaimed`: 完了して回収された、時刻を残さずに完了した、または表から捨てられた投入
        /// - `Unavailable`: `Error` で終わった投入、別 device の印、世代違いの印、払い出していない番号（0 を含む）
        fn gpu_timing(&self, token: SubmitToken) -> GpuTiming {
            if check_token_owner(&token, self.id, self.current_generation()).is_err() {
                return GpuTiming::Unavailable;
            }
            self.lock_submissions()
                .timing_of(token.sequence, group_state)
        }

        // dispatch の記録は TASK-775 のポインタ。
        /// 引数を検査し、通ったら記録先に dispatch を 1 件積む。command buffer と encoder は投入の時に作る。
        ///
        /// 照らす順は、記録先（この device の開いている表にあるか。表から外さない）、パイプライン
        /// （別の device は `DeviceMismatch`、表に無ければ `InvalidArgument`）、束縛のバッファ（並びの順。
        /// 別の device は `DeviceMismatch`、表に無い・世代違いは `InvalidArgument`）、その後に引数の値の検査。
        /// 引数の値の検査の後に、パイプラインの handle が持つ能力の要求の列を能力の問合せに当て直し、
        /// 最初の不足 1 件を `CapabilityInsufficient` で返す（TASK-176 のポインタ）。列が空なら問い合わせない。
        /// 拒否は記録先の表・device の状態を変えない。通ったら記録を積んで `Ok(())` を返す。
        fn dispatch_ex(
            &self,
            encoder: &mut CommandEncoder,
            pipeline: &fandhe_silicon_core::execution::PipelineHandle,
            bindings: &[fandhe_silicon_core::execution::Binding<'_>],
            consts: &[fandhe_silicon_core::execution::ConstantBinding<'_>],
            dispatch_dims: [u32; 3],
            threads_per_threadgroup: [u32; 3],
            threadgroup_memory: &[fandhe_silicon_core::execution::ThreadgroupMemory],
        ) -> Result<(), ContractError> {
            self.check_not_lost()?;
            if !self.open.is_open(encoder.__backend_id()) {
                return Err(ContractError::InvalidArgument(
                    "encoder is not open on this device".into(),
                ));
            }

            if pipeline.__backend_device_id() != self.id {
                return Err(ContractError::DeviceMismatch);
            }
            let (layout_slots, pipeline_max_total_threads, pipeline_static_threadgroup_memory) = {
                let pipelines = self.lock_pipelines();
                let Some((state, layout)) = pipelines.map.get(&pipeline.__backend_id()) else {
                    return Err(ContractError::InvalidArgument(
                        "pipeline handle is not in this device's table".into(),
                    ));
                };
                (
                    layout.slots.clone(),
                    to_u64(state.maxTotalThreadsPerThreadgroup())?,
                    to_u64(state.staticThreadgroupMemoryLength())?,
                )
            };

            let mut binding_args = Vec::with_capacity(bindings.len());
            for binding in bindings {
                let buffer_len =
                    self.with_buffer(binding.buffer, |entry| Ok(entry.allocation_len))?;
                binding_args.push(BindingArg {
                    slot: binding.slot,
                    offset: binding.offset,
                    buffer_len,
                });
            }
            let constant_args: Vec<ConstantArg> = consts
                .iter()
                .map(|c| ConstantArg {
                    slot: c.slot,
                    len: c.bytes.len(),
                })
                .collect();
            let threadgroup_args: Vec<ThreadgroupArg> = threadgroup_memory
                .iter()
                .map(|t| ThreadgroupArg {
                    index: t.index,
                    bytes: t.bytes,
                })
                .collect();

            let max_threads = self.device.maxThreadsPerThreadgroup();
            check_dispatch_args(&DispatchArgs {
                dispatch_dims,
                threads_per_threadgroup,
                bindings: &binding_args,
                constants: &constant_args,
                threadgroup_memory: &threadgroup_args,
                layout_slots: &layout_slots,
                pipeline_max_total_threads,
                pipeline_static_threadgroup_memory,
                device_max_threadgroup_memory: to_u64(self.device.maxThreadgroupMemoryLength())?,
                device_max_threads_per_threadgroup: [
                    to_u64(max_threads.width)?,
                    to_u64(max_threads.height)?,
                    to_u64(max_threads.depth)?,
                ],
                max_dispatch_dims: self.limits.max_dispatch_dims,
            })?;
            check_requirements(self, pipeline.__backend_requirements())?;

            let record = DispatchRecord {
                pipeline: pipeline.__backend_id(),
                bindings: bindings
                    .iter()
                    .map(|binding| RecordedBinding {
                        slot: binding.slot,
                        buffer_id: binding.buffer.__backend_id(),
                        generation: binding.buffer.__backend_generation(),
                        offset: binding.offset,
                    })
                    .collect(),
                constants: consts
                    .iter()
                    .map(|constant| (constant.slot, constant.bytes.to_vec()))
                    .collect(),
                dispatch_dims,
                threads_per_threadgroup,
                threadgroup_memory: threadgroup_memory
                    .iter()
                    .map(|memory| (memory.index, memory.bytes))
                    .collect(),
            };
            self.open.record(encoder.__backend_id(), record)?;
            encoder.__backend_record();
            Ok(())
        }

        /// `limits()` の `max_buffer_bytes` と同じ値を返す。
        fn max_buffer_bytes(&self) -> u64 {
            self.limits.max_buffer_bytes
        }

        // TASK-436 のポインタ。
        /// 引数の宣言を C8、C7、C4、C5、C6 の順に照らし、通ったら `dispatch_ex` を 1 回呼んでその結果を返す。
        ///
        /// C4 の容量は束縛のバッファの実際の長さ、上限は `limits()` の `max_buffer_bytes`。C8・C7 の違反は
        /// ハンドルを表で引かずに返す。C4 の段で束縛のハンドルを並びの順に照らし、別の device のものは
        /// `DeviceMismatch`、表に無いもの・世代や大きさが表の項目と違うものは `InvalidArgument` で返す
        /// （どちらも `dispatch_ex` は呼ばない）。項目は BIND-52。
        // 引数は dispatch の宣言の並びそのままで、まとめる型を挟まない。
        #[allow(clippy::too_many_arguments)]
        fn dispatch_checked(
            &self,
            encoder: &mut CommandEncoder,
            pipeline: &PipelineHandle,
            bindings: &[fandhe_silicon_core::execution::Binding<'_>],
            consts: &[fandhe_silicon_core::execution::ConstantBinding<'_>],
            declared: &[OperandSpec<'_>],
            dispatch_dims: [u32; 3],
            threads_per_threadgroup: [u32; 3],
            threadgroup_memory: &[fandhe_silicon_core::execution::ThreadgroupMemory],
        ) -> Result<(), ContractError> {
            self.check_not_lost()?;
            let operand_bindings: Vec<OperandBinding> = bindings
                .iter()
                .map(|b| OperandBinding {
                    slot: b.slot,
                    offset: b.offset,
                })
                .collect();
            let operand_consts: Vec<OperandConstant<'_>> = consts
                .iter()
                .map(|c| OperandConstant {
                    slot: c.slot,
                    bytes: c.bytes,
                })
                .collect();
            let capacity = |i: usize| -> Result<u64, ContractError> {
                let Some(binding) = bindings.get(i) else {
                    return Err(ContractError::InvalidArgument(
                        "binding position is out of range".into(),
                    ));
                };
                self.with_buffer(binding.buffer, |entry| {
                    check_handle_record(
                        binding.buffer.__backend_generation(),
                        binding.buffer.size(),
                        entry.generation,
                        entry.allocation_len,
                    )
                })
            };
            check_declared_operands(
                declared,
                &operand_bindings,
                &operand_consts,
                capacity,
                self.limits.max_buffer_bytes,
            )?;
            self.dispatch_ex(
                encoder,
                pipeline,
                bindings,
                consts,
                dispatch_dims,
                threads_per_threadgroup,
                threadgroup_memory,
            )
        }
    }

    /// Metal から読んだ `NSUInteger` を `u64` にする。収まらなければ切り詰めず `InvalidArgument` にする。
    fn to_u64(value: usize) -> Result<u64, ContractError> {
        u64::try_from(value)
            .map_err(|_| ContractError::InvalidArgument("value does not fit u64".into()))
    }

    /// `allocate` が Metal のバッファを作る前に通す検査。
    ///
    /// 共通の `validate_allocation_size` は上限だけを見て 0 を通す。長さ 0 を Metal に渡したときの
    /// 振る舞いには頼らず、呼び出し側の引数の誤りとして、この背後実装では 0 を先に
    /// `InvalidArgument` で拒む。
    fn validate_allocation_request(
        byte_len: u64,
        max_buffer_bytes: u64,
    ) -> Result<(), ContractError> {
        if byte_len == 0 {
            return Err(ContractError::InvalidArgument(
                "allocation size must be greater than zero".into(),
            ));
        }
        validate_allocation_size(byte_len, max_buffer_bytes)
    }

    /// 範囲を検査してから、`bytes` を `entry` のバッファの `offset` から書き込む。`upload` とゼロ化が共有する。
    ///
    /// 検査に当たると、バッファの内容を変えずに `InvalidArgument` を返す。
    /// 書き込みの排他は `&mut BufferEntry` が型で示す。`upload` は表の錠の中の `get_mut` で借りた項目を、
    /// ゼロ化は表から外して所有している項目を渡す。共有参照からは書けない。非公開。
    fn write_range(
        entry: &mut BufferEntry,
        offset: u64,
        bytes: &[u8],
    ) -> Result<(), ContractError> {
        let buffer = &entry.buffer;
        let len = u64::try_from(bytes.len())
            .map_err(|_| ContractError::InvalidArgument("data length does not fit u64".into()))?;
        let allocation_len = u64::try_from(buffer.length())
            .map_err(|_| ContractError::InvalidArgument("buffer length does not fit u64".into()))?;
        let (offset, _) = host_range(offset, len, allocation_len)?;
        if !bytes.is_empty() {
            let base = buffer.contents().as_ptr().cast::<u8>();
            // SAFETY: バッファは shared の storage なので `contents()` は CPU から書ける
            // `buffer.length()` バイトの領域を指し、`entry` が `Retained` を持つので書き込みの間は生きている。
            // `host_range`（`validate_buffer_range` を呼ぶ）が `offset + bytes.len() <= length()` を保証している。
            // `upload` の経路では先に `entry.allocation_len` で範囲を照らし、ここで実長でも照らす（両方で照らす）。
            // `&mut BufferEntry` を受けているので、この領域を CPU 側で読み書きする他の参照は同時に存在しない
            // （表の項目は表の錠の中で、または表から外して単独で所有した状態でしか借りられない）。
            // GPU の読み書きと重ならないことは、このバッファを使った投入がすべて完了していることの確かめに根拠を置く。
            // `upload` は表の錠と投入の錠の中で `check_not_in_use` が確かめてから書く。ゼロ化は、
            // `free` と `release_finished` が同じ判定（`InFlightUses::in_use`）で確かめてから
            // 表の外で単独で所有した項目に対して行う。`bytes` は呼び出し側の借用した領域で、
            // Metal の領域とは重ならない。
            unsafe {
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), base.add(offset), bytes.len());
            }
        }
        Ok(())
    }

    /// `entry` のバッファの全バイトを 0 にする。
    fn zero_fill(entry: &mut BufferEntry) -> Result<(), ContractError> {
        let total = u64::try_from(entry.buffer.length())
            .map_err(|_| ContractError::InvalidArgument("buffer length does not fit u64".into()))?;
        let mut offset: u64 = 0;
        while offset < total {
            let remaining = total - offset;
            let step = remaining.min(ZEROS.len() as u64);
            // `step` は `ZEROS.len()` 以下なので usize に収まる。
            let chunk = &ZEROS[..usize::try_from(step).unwrap_or(ZEROS.len())];
            write_range(entry, offset, chunk)?;
            offset += step;
        }
        Ok(())
    }

    /// `values` の `index` 番の function constant に、種別 `kind` の値 `bytes` を設定する。
    ///
    /// `ComputeOps::create_pipeline` が `prepare_constants` の結果を渡して呼ぶ。`U32` と `Bool` の両方を
    /// この 1 つの関数が扱う。`bytes` の長さが `kind` の大きさと違えば、Metal を呼ばずに失敗で返す。
    fn set_constant(
        values: &MTLFunctionConstantValues,
        index: u32,
        kind: ConstantKind,
        bytes: &[u8],
    ) -> Result<(), ContractError> {
        let failed = |detail: &str| ContractError::BackendFailure {
            op: "create_pipeline",
            backend: BACKEND,
            detail: detail.into(),
        };
        if bytes.len() != kind.byte_len() {
            return Err(failed("function constant size does not match its type"));
        }
        let data_type = match kind {
            ConstantKind::UInt => MTLDataType::UInt,
            ConstantKind::Bool => MTLDataType::Bool,
        };
        // 範囲は `prepare_constants` でも検査済みだが、この関数単体でも SAFETY の根拠を保つために再確認する。
        if index > MAX_FUNCTION_CONSTANT_INDEX {
            return Err(ContractError::InvalidArgument(format!(
                "function constant index out of range: {index} (max {MAX_FUNCTION_CONSTANT_INDEX})"
            )));
        }
        let index = usize::try_from(index).map_err(|_| failed("function constant index"))?;
        // 4 バイトにそろえた局所の値へ写して、その先頭を渡す。`UInt` は 4 バイト、`Bool` は 1 バイトだけが読まれる。
        let mut local = Aligned4([0_u8; 4]);
        local.0[..bytes.len()].copy_from_slice(bytes);
        let value = core::ptr::NonNull::from(&mut local).cast::<core::ffi::c_void>();
        // SAFETY: `setConstantValue_type_atIndex` に渡す `value` は、局所の値 `local` を指す非 null のポインタで、
        // この呼び出しの間だけ生きる。`local` は 4 バイトで 4 バイトにそろえてあり、Metal が読む大きさ
        // （`UInt` は 4 バイト、`Bool` は 1 バイト）とアラインメントが `data_type` と一致する。
        // `bytes` の長さは直前で `kind.byte_len()` と照合した。`index` は直前で MSL の範囲（0〜65535）に
        // 入ることを検査済みで、`usize` への変換で値は失われない。MSL 4.1 の 5.8 節は 0〜65535 を有効な
        // index とし、Apple の `makeFunction(name:constantValues:)` の文書は、関数に宣言の無い index の値を
        // 関数の生成で無視すると書く。範囲内なら宣言の有無を問わない。
        unsafe {
            values.setConstantValue_type_atIndex(value, data_type, index);
        }
        Ok(())
    }

    /// function constant の値を置く 4 バイトの領域。`UInt` の読み出しに要る 4 バイトのアラインメントをそろえる。
    #[repr(align(4))]
    struct Aligned4([u8; 4]);

    /// reflection の引数の数と、バッファの引数を slot の昇順で読む。
    // `arguments()` と `MTLArgument` の読み出しはこの関数だけが使う。
    #[allow(deprecated)]
    fn read_reflection(
        reflection: &MTLComputePipelineReflection,
    ) -> Result<PipelineReflection, ContractError> {
        let arguments = reflection.arguments().to_vec();
        let mut buffers = Vec::new();
        for a in &arguments {
            if a.r#type() == objc2_metal::MTLArgumentType::Buffer {
                buffers.push(classify_reflected_buffer(
                    a.index(),
                    a.bufferDataSize(),
                    metal_data_type(a.bufferDataType()),
                )?);
            }
        }
        buffers.sort_by_key(|b| b.slot);
        Ok(PipelineReflection {
            argument_count: arguments.len(),
            buffers,
        })
    }

    /// `MTLDataType` を reflection の要素の型に写す。対応表に無い型は `Other`。
    fn metal_data_type(t: MTLDataType) -> ReflectedDataType {
        match t {
            MTLDataType::Float => ReflectedDataType::Float,
            MTLDataType::Half => ReflectedDataType::Half,
            MTLDataType::UInt => ReflectedDataType::UInt,
            MTLDataType::Int => ReflectedDataType::Int,
            MTLDataType::Bool => ReflectedDataType::Bool,
            MTLDataType::Struct => ReflectedDataType::Struct,
            other => ReflectedDataType::Other(u64::try_from(other.0).unwrap_or(u64::MAX)),
        }
    }

    /// NSError の説明文を取り出す。
    fn describe(error: &objc2_foundation::NSError) -> String {
        error.localizedDescription().to_string()
    }

    impl MetalDevice {
        /// `create_pipeline` と同じ入力の分類・検査・コンパイル・特殊化で関数を作る。
        fn compile_function(
            &self,
            input: &PipelineInput<'_>,
            layout: &BindingLayout,
        ) -> Result<Retained<ProtocolObject<dyn MTLFunction>>, ContractError> {
            let (source, entry_point, constants, specialized) = classify_pipeline_input(input)?;
            let plan = compile_plan(input)?;
            check_unique_slots(&layout.slots)?;
            let prepared = prepare_constants(constants)?;
            let options = compile_options(plan)?;

            let rejected = |kind: &'static str, what: &str, error: &objc2_foundation::NSError| {
                ContractError::ArtifactRejected {
                    kind,
                    reason: format!("{what}: {}", describe(error)),
                }
            };
            let library = self
                .device
                .newLibraryWithSource_options_error(&NSString::from_str(source), options.as_deref())
                .map_err(|e| rejected("msl", "MSL compilation failed", &e))?;
            let name = NSString::from_str(entry_point);
            // 特殊化しない関数から function constant の宣言を読み、必須の定数が渡されているかを
            // 特殊化の前に自分で確かめる（Metal の結果に頼らない）。`Msl` は定数の並びが空として扱う。
            let base = library.newFunctionWithName(&name).ok_or_else(|| {
                ContractError::ArtifactRejected {
                    kind: "msl",
                    reason: format!("entry point `{entry_point}` was not found in the MSL source"),
                }
            })?;
            let declared: Vec<(usize, bool)> = base
                .functionConstantsDictionary()
                .allValues()
                .to_vec()
                .iter()
                .map(|c| (c.index(), c.required()))
                .collect();
            let provided: Vec<u32> = prepared.iter().map(|(index, _, _)| *index).collect();
            let missing = missing_required_constants(&declared, &provided);
            if !missing.is_empty() {
                return Err(ContractError::ArtifactRejected {
                    kind: "msl",
                    reason: missing_required_reason(&missing),
                });
            }
            let function = if !specialized {
                base
            } else {
                let values = MTLFunctionConstantValues::new();
                for (index, kind, bytes) in &prepared {
                    set_constant(&values, *index, *kind, bytes)?;
                }
                library
                    .newFunctionWithName_constantValues_error(&name, &values)
                    .map_err(|e| rejected("msl", "MSL function specialization failed", &e))?
            };
            Ok(function)
        }

        /// パイプライン状態を `layout` の写しと一緒に表に置き、handle を返す。
        fn register_pipeline(
            &self,
            state: Retained<ProtocolObject<dyn MTLComputePipelineState>>,
            layout: &BindingLayout,
        ) -> Result<PipelineHandle, ContractError> {
            self.register_pipeline_requiring(state, layout, Vec::new())
        }

        /// `register_pipeline` に、まとめた能力の要求の列を持たせた handle を返す（TASK-176 のポインタ）。
        fn register_pipeline_requiring(
            &self,
            state: Retained<ProtocolObject<dyn MTLComputePipelineState>>,
            layout: &BindingLayout,
            requirements: Vec<Requirement>,
        ) -> Result<PipelineHandle, ContractError> {
            let handle = self.register_pipeline_entry(state, layout)?;
            Ok(PipelineHandle::__backend_new_with_requirements(
                handle.__backend_id(),
                self.id,
                requirements,
            ))
        }

        /// パイプライン状態を表に置き、要求の無い handle を返す。
        fn register_pipeline_entry(
            &self,
            state: Retained<ProtocolObject<dyn MTLComputePipelineState>>,
            layout: &BindingLayout,
        ) -> Result<PipelineHandle, ContractError> {
            let mut pipelines = self.lock_pipelines();
            let id =
                take_next(&pipelines.next_id).ok_or_else(|| ContractError::BackendFailure {
                    op: "create_pipeline",
                    backend: BACKEND,
                    detail: "pipeline id space is exhausted".into(),
                })?;
            pipelines.map.insert(id, (state, layout.clone()));
            Ok(PipelineHandle::__backend_new(id, self.id))
        }

        /// 関数から reflection 付きでパイプライン状態を作り、引数の数とバッファの引数ごとの
        /// slot・バイト長・型を返す。表には置かない。バイト長 0 は `ReflectedSize::Unchecked`、
        /// 型 `Struct` は `ReflectedDataType::Struct`。
        #[cfg_attr(not(test), allow(dead_code))]
        fn reflect_function(
            &self,
            function: &ProtocolObject<dyn MTLFunction>,
        ) -> Result<
            (
                Retained<ProtocolObject<dyn MTLComputePipelineState>>,
                PipelineReflection,
            ),
            ContractError,
        > {
            let descriptor = MTLComputePipelineDescriptor::new();
            descriptor.setComputeFunction(Some(function));
            let mut reflection = None;
            let state = self
                .device
                .newComputePipelineStateWithDescriptor_options_reflection_error(
                    &descriptor,
                    MTLPipelineOption::BindingInfo,
                    Some(&mut reflection),
                )
                .map_err(|e| ContractError::ArtifactRejected {
                    kind: "compute-pipeline",
                    reason: format!("pipeline state creation failed: {}", describe(&e)),
                })?;
            let reflection = reflection.ok_or_else(|| ContractError::BackendFailure {
                op: "create_pipeline",
                backend: BACKEND,
                detail: "pipeline reflection was not returned".into(),
            })?;
            Ok((state, read_reflection(&reflection)?))
        }
    }

    /// 公開の `Device`（`MetalDeviceProvider::request` が返す `Box<dyn Device>`）からは
    /// `Device::compute()` でこの実装へ届く（TASK-2956 のポインタ。`create_pipeline` の実装は TASK-773 のポインタ）。
    impl ComputeOps for MetalDevice {
        /// MSL のソースから compute パイプラインを作り、表に登録して返す。
        ///
        /// 受け付けるのは `Msl`・`MslSpecialized`・`MslWithOptions`・`MslSpecializedWithOptions`。
        /// オプション付きの入力は、`Safe` なら数学モードを設定し、`Fast` と `MslFloatFunctions::Fast` は
        /// 何も設定せず、`Precise` なら関数の精度を設定する。言語版は設定しない。設定の関数を持たない
        /// 環境では `Unsupported`。`Msl`・`MslSpecialized` は既定のオプションでコンパイルする。
        /// 入力の分類・`layout.slots` と function constant の
        /// 重複の検査は Metal の API を呼ぶ前に行う。ライブラリのコンパイルと、特殊化しない関数からの
        /// function constant の宣言の読み出しの後、特殊化の前に、必須の定数（`is_function_constant_defined` で
        /// 守られていないもの）がすべて渡されているかを確かめ、足りなければ `ArtifactRejected { kind: "msl" }`
        /// を返す。`Msl` は定数の並びが空として扱うので、必須の定数を持つカーネルは拒まれる。
        /// `MslSpecialized` は function constant が空でも特殊化の API（`newFunctionWithName_constantValues_error`）で
        /// 関数を作る。Metal 側の失敗は握りつぶさず `ArtifactRejected` に写す。
        /// `layout` は検査したうえで写しを表に持つだけで、カーネルの引数とは突き合わせない。
        /// 模擬のロストの後と、検出でロストへ移った後は、入力を照らす前に、呼んだ時点の世代を載せた `DeviceLost` を返す（TASK-557）。
        fn create_pipeline(
            &self,
            input: PipelineInput<'_>,
            layout: &BindingLayout,
        ) -> Result<PipelineHandle, ContractError> {
            self.check_not_lost()?;
            let function = self.compile_function(&input, layout)?;
            let state = self
                .device
                .newComputePipelineStateWithFunction_error(&function)
                .map_err(|e| ContractError::ArtifactRejected {
                    kind: "compute-pipeline",
                    reason: format!("pipeline state creation failed: {}", describe(&e)),
                })?;
            self.register_pipeline(state, layout)
        }

        /// 能力の要求を照らしてから compute パイプラインを作り、まとめた要求の列を持つ handle を返す（TASK-176 のポインタ）。
        ///
        /// 順は、ロスト、宣言のまとめ、入力の分類、計画・slot・定数の検査、能力、Metal の API。
        /// 不足は最初の 1 件の `CapabilityInsufficient` で、Metal の API を呼ばずに返す。
        fn create_pipeline_with_requirements(
            &self,
            input: PipelineInput<'_>,
            layout: &BindingLayout,
            requirements: &[Requirement],
        ) -> Result<PipelineHandle, ContractError> {
            self.check_not_lost()?;
            let (_, merged) = accept_compute_request(self, &input, layout, requirements)?;
            let function = self.compile_function(&input, layout)?;
            let state = self
                .device
                .newComputePipelineStateWithFunction_error(&function)
                .map_err(|e| ContractError::ArtifactRejected {
                    kind: "compute-pipeline",
                    reason: format!("pipeline state creation failed: {}", describe(&e)),
                })?;
            self.register_pipeline_requiring(state, layout, merged)
        }

        /// MSL の 4 つの入力のキャッシュキーを返す（TASK-501 のポインタ）。パイプラインは作らない。
        ///
        /// 欄の作り方は `metal_cache_key`。`compiler_version`・`driver_version` は、OS の版の文字列
        /// （`NSProcessInfo` の `operatingSystemVersionString`）と device 名（`MTLDevice::name`）から作る。
        fn pipeline_cache_key(
            &self,
            input: &PipelineInput<'_>,
            bounds_checked: bool,
        ) -> Option<CacheKey> {
            let os_version = NSProcessInfo::processInfo()
                .operatingSystemVersionString()
                .to_string();
            let device_name = self.device.name().to_string();
            metal_cache_key(
                input,
                bounds_checked,
                cache_key_version(&os_version, &device_name),
            )
        }
    }

    #[cfg(feature = "artifact-inspection")]
    impl MetalDevice {
        /// `path_str` の binary archive を使い、`layout` で表に置いたパイプラインを作る。
        fn pipeline_from_binary_archive(
            &self,
            source: &str,
            entry_point: &str,
            math_mode: MslMathMode,
            path_str: &str,
            fail_on_archive_miss: bool,
            layout: &BindingLayout,
        ) -> Result<PipelineHandle, ContractError> {
            let input = PipelineInput::MslWithOptions {
                source,
                entry_point,
                math_mode,
            };
            let function = self.compile_function(&input, layout)?;
            let archive_descriptor = MTLBinaryArchiveDescriptor::new();
            archive_descriptor.setUrl(Some(&NSURL::fileURLWithPath(&NSString::from_str(path_str))));
            let archive = self
                .device
                .newBinaryArchiveWithDescriptor_error(&archive_descriptor)
                .map_err(|e| ContractError::ArtifactRejected {
                    kind: "binary-archive",
                    reason: format!("binary archive loading failed: {}", describe(&e)),
                })?;
            let descriptor = MTLComputePipelineDescriptor::new();
            descriptor.setComputeFunction(Some(&function));
            descriptor.setBinaryArchives(Some(&NSArray::from_retained_slice(&[archive])));
            let options = if fail_on_archive_miss {
                MTLPipelineOption::FailOnBinaryArchiveMiss
            } else {
                MTLPipelineOption::None
            };
            let state = self
                .device
                .newComputePipelineStateWithDescriptor_options_reflection_error(
                    &descriptor,
                    options,
                    None,
                )
                .map_err(|e| ContractError::ArtifactRejected {
                    kind: "compute-pipeline",
                    reason: format!("pipeline state creation failed: {}", describe(&e)),
                })?;
            self.register_pipeline(state, layout)
        }
    }

    /// feature `artifact-inspection` のビルドで `Device::artifact_hooks()` が返す実装（TASK-492 のポインタ）。
    #[cfg(feature = "artifact-inspection")]
    impl ArtifactHooks for MetalDevice {
        /// MSL を数学モードつきでコンパイルし、`path` へ binary archive を書き出して、書き出したバイト列を返す。
        ///
        /// `path` は絶対パス。Metal の失敗は `ArtifactRejected { kind: "binary-archive" }`。
        /// パイプライン状態は作らず、表にも置かない。
        /// 模擬のロストの後は、パスを照らす前に、呼んだ時点の世代を載せた `DeviceLost` を返す（TASK-557）。
        fn compile_and_write_binary_archive(
            &self,
            source: &str,
            entry_point: &str,
            math_mode: MslMathMode,
            path: &std::path::Path,
        ) -> Result<Vec<u8>, ContractError> {
            self.check_not_lost()?;
            let path_str = artifact_path_str(path)?;
            let input = PipelineInput::MslWithOptions {
                source,
                entry_point,
                math_mode,
            };
            let function = self.compile_function(&input, &BindingLayout::new(Vec::new()))?;
            let rejected =
                |what: &str, error: &objc2_foundation::NSError| ContractError::ArtifactRejected {
                    kind: "binary-archive",
                    reason: format!("{what}: {}", describe(error)),
                };
            let descriptor = MTLComputePipelineDescriptor::new();
            descriptor.setComputeFunction(Some(&function));
            let archive = self
                .device
                .newBinaryArchiveWithDescriptor_error(&MTLBinaryArchiveDescriptor::new())
                .map_err(|e| rejected("binary archive creation failed", &e))?;
            archive
                .addComputePipelineFunctionsWithDescriptor_error(&descriptor)
                .map_err(|e| rejected("adding the pipeline to the binary archive failed", &e))?;
            let url = NSURL::fileURLWithPath(&NSString::from_str(path_str));
            archive
                .serializeToURL_error(&url)
                .map_err(|e| rejected("binary archive serialization failed", &e))?;
            read_written_artifact(path, ARTIFACT_READ_LIMIT)
        }

        /// MSL と `path` の binary archive からパイプラインを作り、空の layout で表に置いて handle を返す。
        ///
        /// `path` は絶対パス。`fail_on_archive_miss` が `true` のときは archive に無いと作成が失敗する。
        /// archive の読み込みの失敗は `ArtifactRejected { kind: "binary-archive" }`、
        /// パイプライン状態の作成の失敗は `ArtifactRejected { kind: "compute-pipeline" }`。
        /// 模擬のロストの後は、パスを照らす前に、呼んだ時点の世代を載せた `DeviceLost` を返す（TASK-557）。
        fn create_pipeline_from_archive_path(
            &self,
            source: &str,
            entry_point: &str,
            math_mode: MslMathMode,
            path: &std::path::Path,
            fail_on_archive_miss: bool,
        ) -> Result<PipelineHandle, ContractError> {
            self.check_not_lost()?;
            let path_str = artifact_path_str(path)?;
            let layout = BindingLayout::new(Vec::new());
            self.pipeline_from_binary_archive(
                source,
                entry_point,
                math_mode,
                path_str,
                fail_on_archive_miss,
                &layout,
            )
        }

        /// MSL と `path` の binary archive から、`declared` の slot の並びの layout でパイプラインを作り、表に置いて handle を返す。
        ///
        /// slot の重複と宣言の次元数の検査、`path`（絶対パス）の検査は device とファイルに触る前に行う。
        /// 失敗の種類は `create_pipeline_from_archive_path` と同じ。
        /// 模擬のロストの後は、slot と宣言とパスを照らす前に、呼んだ時点の世代を載せた `DeviceLost` を返す（TASK-557）。
        fn create_pipeline_checked_from_archive_path(
            &self,
            source: &str,
            entry_point: &str,
            math_mode: MslMathMode,
            path: &std::path::Path,
            fail_on_archive_miss: bool,
            declared: &[OperandSpec<'_>],
        ) -> Result<PipelineHandle, ContractError> {
            self.check_not_lost()?;
            let layout = BindingLayout::new(declared.iter().map(|d| d.slot).collect());
            check_unique_slots(&layout.slots)?;
            validate_declared_operands(declared, &layout)?;
            let path_str = artifact_path_str(path)?;
            self.pipeline_from_binary_archive(
                source,
                entry_point,
                math_mode,
                path_str,
                fail_on_archive_miss,
                &layout,
            )
        }

        /// `metallib_path` の metallib から `entry_point` の関数を読み、`declared` の slot の並びの layout で表に置いて handle を返す。
        ///
        /// slot の重複と宣言の次元数の検査、`metallib_path`（絶対パス）の検査は device とファイルに触る前に行う。
        /// MSL のソースからはコンパイルしない。読み込みの失敗と入口の名前が無いときは `ArtifactRejected { kind: "metallib" }`。
        /// 模擬のロストの後は、slot と宣言とパスを照らす前に、呼んだ時点の世代を載せた `DeviceLost` を返す（TASK-557）。
        fn create_pipeline_checked_from_metallib(
            &self,
            metallib_path: &std::path::Path,
            entry_point: &str,
            declared: &[OperandSpec<'_>],
        ) -> Result<PipelineHandle, ContractError> {
            self.check_not_lost()?;
            let layout = BindingLayout::new(declared.iter().map(|d| d.slot).collect());
            check_unique_slots(&layout.slots)?;
            validate_declared_operands(declared, &layout)?;
            let path_str = artifact_path_str(metallib_path)?;
            let library = self
                .device
                .newLibraryWithURL_error(&NSURL::fileURLWithPath(&NSString::from_str(path_str)))
                .map_err(|e| ContractError::ArtifactRejected {
                    kind: "metallib",
                    reason: format!("metallib loading failed: {}", describe(&e)),
                })?;
            let function = library
                .newFunctionWithName(&NSString::from_str(entry_point))
                .ok_or_else(|| ContractError::ArtifactRejected {
                    kind: "metallib",
                    reason: format!("entry point `{entry_point}` was not found in the metallib"),
                })?;
            let (state, _reflection) = self.reflect_function(&function)?;
            self.register_pipeline(state, &layout)
        }
    }

    /// 色の形式を Metal の形式に写す。写せない値は下位の呼び出しの前に `Unsupported` で返す。
    #[cfg(feature = "graphics")]
    fn metal_color_format(
        format: PixelFormat,
        op: &'static str,
    ) -> Result<MTLPixelFormat, ContractError> {
        match format {
            PixelFormat::Rgba8Unorm => Ok(MTLPixelFormat::RGBA8Unorm),
            PixelFormat::Bgra8Unorm => Ok(MTLPixelFormat::BGRA8Unorm),
            PixelFormat::Rgba32Float => Ok(MTLPixelFormat::RGBA32Float),
            _ => Err(ContractError::Unsupported {
                op,
                backend: BACKEND,
            }),
        }
    }

    /// 深度の形式を Metal の形式に写す。写せない値は下位の呼び出しの前に `Unsupported` で返す。
    #[cfg(feature = "graphics")]
    fn metal_depth_format(
        format: DepthFormat,
        op: &'static str,
    ) -> Result<MTLPixelFormat, ContractError> {
        match format {
            DepthFormat::Depth32Float => Ok(MTLPixelFormat::Depth32Float),
            _ => Err(ContractError::Unsupported {
                op,
                backend: BACKEND,
            }),
        }
    }

    /// 深度の比較関数を Metal の比較関数に写す。写せない値は下位の呼び出しの前に `Unsupported` で返す。
    #[cfg(feature = "graphics")]
    fn metal_compare_function(
        compare: CompareFunction,
        op: &'static str,
    ) -> Result<MTLCompareFunction, ContractError> {
        match compare {
            CompareFunction::Less => Ok(MTLCompareFunction::Less),
            CompareFunction::LessEqual => Ok(MTLCompareFunction::LessEqual),
            CompareFunction::Always => Ok(MTLCompareFunction::Always),
            _ => Err(ContractError::Unsupported {
                op,
                backend: BACKEND,
            }),
        }
    }

    /// `Unsupported` を返す。`GraphicsOps` の描画・記録の側のメソッドが、引数を検査せずに返す。
    #[cfg(feature = "graphics")]
    fn graphics_unsupported<T>(op: &'static str) -> Result<T, ContractError> {
        Err(ContractError::Unsupported {
            op,
            backend: BACKEND,
        })
    }

    /// 描画のパイプラインの色の添え物 0 の形式。2 つの作成の口は形式の引数を持たず、どちらもこの形式で作る。
    #[cfg(feature = "graphics")]
    const RENDER_PIPELINE_COLOR_FORMAT: PixelFormat = PixelFormat::Rgba8Unorm;

    #[cfg(feature = "graphics")]
    impl MetalDevice {
        /// 1 つの段の関数を作り、関数の種類が段と合うことを照らす。`new_render_pipeline` が使う。
        ///
        /// コンパイル・必須の定数の確かめ・特殊化は `compile_function`（compute と同じ手順）。入力は `check_render_inputs` で
        /// 照らし済みで、`compile_function` の中の入力の検査は同じ結果をやり直すだけ。種類の合わない関数は記述子に渡す前に拒む。
        fn render_function(
            &self,
            op: &'static str,
            stage: RenderStage,
            input: &PipelineInput<'_>,
            layout: &BindingLayout,
        ) -> Result<Retained<ProtocolObject<dyn MTLFunction>>, ContractError> {
            let function = self
                .compile_function(input, layout)
                .map_err(|e| stage.map_error(op, e))?;
            let expected = match stage {
                RenderStage::Vertex => MTLFunctionType::Vertex,
                RenderStage::Fragment => MTLFunctionType::Fragment,
            };
            if function.functionType() != expected {
                return Err(stage.wrong_function_kind());
            }
            Ok(function)
        }

        /// 描画のパイプラインを 1 つ作り、形式と `layout` の写しと一緒に表に置いて handle を返す。
        ///
        /// `create_render_pipeline`・`create_render_pipeline_with_depth` の実体。順は、ロストの照らし、入力の照らし
        /// （`check_render_inputs`）、形式の写し、頂点の関数、フラグメントの関数、状態の作成、表への登録。
        /// どの失敗でも表は変わらない。
        fn new_render_pipeline(
            &self,
            op: &'static str,
            vs: &PipelineInput<'_>,
            fs: &PipelineInput<'_>,
            layout: &BindingLayout,
            depth_format: Option<DepthFormat>,
        ) -> Result<PipelineHandle, ContractError> {
            self.check_not_lost()?;
            check_render_inputs(op, vs, fs, &layout.slots)?;
            let color_pixel_format = metal_color_format(RENDER_PIPELINE_COLOR_FORMAT, op)?;
            let depth_pixel_format = depth_format
                .map(|format| metal_depth_format(format, op))
                .transpose()?;
            let vertex = self.render_function(op, RenderStage::Vertex, vs, layout)?;
            let fragment = self.render_function(op, RenderStage::Fragment, fs, layout)?;

            let descriptor = MTLRenderPipelineDescriptor::new();
            descriptor.setVertexFunction(Some(&vertex));
            descriptor.setFragmentFunction(Some(&fragment));
            let attachments = descriptor.colorAttachments();
            // SAFETY: `objectAtIndexedSubscript` の前提は、渡す番号が色の添え物の配列の範囲に入ること。渡すのは定数の 0 で、
            // 配列の個数は、Apple の Metal Feature Set Tables の color render target の最大数で、どの GPU family も 8 なので
            // 範囲に入る。配列は直前にこの関数の中で作った記述子のもので、
            // 記述子はこの関数の中だけで持ち、ほかのスレッドや投入とは分け合わない。
            let color = unsafe { attachments.objectAtIndexedSubscript(0) };
            color.setPixelFormat(color_pixel_format);
            if let Some(pixel_format) = depth_pixel_format {
                descriptor.setDepthAttachmentPixelFormat(pixel_format);
            }
            let state = self
                .device
                .newRenderPipelineStateWithDescriptor_error(&descriptor)
                .map_err(|e| ContractError::ArtifactRejected {
                    kind: "render-pipeline",
                    reason: format!("pipeline state creation failed: {}", describe(&e)),
                })?;

            let mut pipelines = self.lock_pipelines();
            let id =
                take_next(&pipelines.next_id).ok_or_else(|| ContractError::BackendFailure {
                    op,
                    backend: BACKEND,
                    detail: "pipeline id space is exhausted".into(),
                })?;
            pipelines.render.insert(
                id,
                RenderPipelineEntry {
                    state,
                    color_format: RENDER_PIPELINE_COLOR_FORMAT,
                    depth_format,
                    layout: layout.clone(),
                },
            );
            Ok(PipelineHandle::__backend_new(id, self.id))
        }

        /// 描画のパイプラインを、能力の要求を照らしてから作り、まとめた要求の列を持つ handle を返す（TASK-176 のポインタ）。
        ///
        /// 順は、ロスト、宣言のまとめ、入力の照らし、能力の照らし（最初の不足 1 件）、`new_render_pipeline`。
        /// 不足のときは Metal の API を呼ばず、表も変えない。
        fn new_render_pipeline_requiring(
            &self,
            op: &'static str,
            vs: &PipelineInput<'_>,
            fs: &PipelineInput<'_>,
            layout: &BindingLayout,
            depth_format: Option<DepthFormat>,
            requirements: &[Requirement],
        ) -> Result<PipelineHandle, ContractError> {
            self.check_not_lost()?;
            let merged = merge_requirements(&[], requirements)?;
            check_render_inputs(op, vs, fs, &layout.slots)?;
            check_requirements(self, &merged)?;
            let handle = self.new_render_pipeline(op, vs, fs, layout, depth_format)?;
            Ok(PipelineHandle::__backend_new_with_requirements(
                handle.__backend_id(),
                self.id,
                merged,
            ))
        }

        /// 描画先の表の錠を取る。表は壊れない更新だけなので、汚れていても中身を使う。
        fn lock_targets(&self) -> MutexGuard<'_, TargetTable<TargetEntry>> {
            self.targets.lock().unwrap_or_else(|e| e.into_inner())
        }

        /// 項目を表に入れて識別子を返す。識別子が尽きたら `None`（項目は落ちる）。錠は入れる間だけ取る。
        fn insert_target(&self, entry: TargetEntry) -> Option<u64> {
            self.lock_targets().insert(entry)
        }

        /// 照らし終えた内容の描画先を 1 つ作って表に入れ、`generation` の handle を返す。`create_offscreen_target*` が使う。
        ///
        /// Metal が作れなかった場合と識別子が尽きた場合は、その描画先のバイト数の `AllocationFailed`。
        fn new_target(
            &self,
            generation: u64,
            target: &MetalTarget,
            depth: Option<DepthConfig>,
        ) -> Result<RenderTargetHandle, ContractError> {
            let (width, height) = (target.width(), target.height());
            let id = create_target(
                target.requested_bytes(),
                || self.new_target_texture(target),
                |texture| {
                    self.insert_target(TargetEntry {
                        texture,
                        width,
                        height,
                        depth,
                    })
                },
            )?;
            Ok(RenderTargetHandle::__backend_new(generation, id, self.id))
        }

        /// 2 次元・Private・mip 1・サンプル 1 のテクスチャを 1 つ作る。`new_target` だけが呼ぶ。
        ///
        /// 幅と高さは `CheckedTarget` の値（作る口が入力の計画で 1 以上・上限以下に照らした値）。
        /// `usize` に収まらない値と、Metal が作れなかった場合は `None`。
        fn new_target_texture(
            &self,
            target: &MetalTarget,
        ) -> Option<Retained<ProtocolObject<dyn MTLTexture>>> {
            let width = usize::try_from(target.width()).ok()?;
            let height = usize::try_from(target.height()).ok()?;
            let &(pixel_format, usage) = target.format();
            let descriptor = MTLTextureDescriptor::new();
            descriptor.setTextureType(MTLTextureType::Type2D);
            descriptor.setPixelFormat(pixel_format);
            // SAFETY: `setWidth` だけを呼ぶ。渡す幅は `CheckedTarget` の値で、フィールドは module `checked_target` の外から書けず、
            // 作る口は入力の計画（`offscreen_target_plan`・`offscreen_pair_plan`）の後にだけ値を作るので、1 以上・上限以下である。
            // 記述子はこの関数の中だけで持つ。
            unsafe { descriptor.setWidth(width) };
            // SAFETY: `setHeight` だけを呼ぶ。渡す高さは `CheckedTarget` の値で、フィールドは module `checked_target` の外から書けず、
            // 作る口は入力の計画（`offscreen_target_plan`・`offscreen_pair_plan`）の後にだけ値を作るので、1 以上・上限以下である。
            // 記述子はこの関数の中だけで持つ。
            unsafe { descriptor.setHeight(height) };
            descriptor.setStorageMode(MTLStorageMode::Private);
            descriptor.setUsage(usage);
            #[cfg(test)]
            if self.target_creation.fails_now() {
                return None;
            }
            self.device.newTextureWithDescriptor(&descriptor)
        }

        /// 描画の記録先の表の錠を取る。表は壊れない更新だけなので、汚れていても中身を使う。
        fn lock_render_encoders(&self) -> MutexGuard<'_, TargetTable<RenderRecording>> {
            self.render_encoders
                .lock()
                .unwrap_or_else(|e| e.into_inner())
        }

        /// 記録先を作らない側のメソッドが返す、`error` を載せた記録先。識別子は 0。
        fn rejected_render_encoder(&self, error: ContractError) -> RenderEncoder {
            RenderEncoder::__backend_new_rejected(self.current_generation(), 0, self.id, error)
        }

        /// 描画先 1 つを表から引き、事実とテクスチャの複製を返す。表の錠は引く間だけ取る。
        fn lookup_render_target(
            &self,
            op: &'static str,
            role: TargetRole,
            handle: &RenderTargetHandle,
        ) -> Result<(TargetFacts, Retained<ProtocolObject<dyn MTLTexture>>), ContractError>
        {
            let mut texture = None;
            let facts = resolve_render_target(
                op,
                role,
                handle.__backend_device_id(),
                self.id,
                handle.__backend_id(),
                |id| {
                    let table = self.lock_targets();
                    let entry = table.map.get(&id)?;
                    texture = Some(entry.texture.clone());
                    Some(TargetFacts {
                        id,
                        width: entry.width,
                        height: entry.height,
                        depth: entry.depth,
                    })
                },
            )?;
            let texture = texture.ok_or_else(|| {
                ContractError::InvalidArgument(format!(
                    "{op}: {} render target is not in this device's table",
                    role.name()
                ))
            })?;
            Ok((facts, texture))
        }

        /// 色の描画先 1 つを引いて照らし、記録先を作る。`create_render_encoder` の本体（TASK-843 のポインタ）。
        ///
        /// 順は、ロスト・駆動・ロスト、device の識別子と表の照らし、深度の設定を持たないことの照らし、
        /// command buffer と render encoder の作成、記録先の表への登録。返す世代は駆動の後の世代。
        /// どの失敗でも表に項目を足さず、開いた encoder があれば閉じてから手放す。
        fn try_create_render_encoder(
            &self,
            op: &'static str,
            target: &RenderTargetHandle,
        ) -> Result<RenderEncoder, ContractError> {
            let (generation, texture) = offscreen_target_request(
                || self.check_not_lost(),
                || self.drive_and_generation(),
                || {
                    let (facts, texture) =
                        self.lookup_render_target(op, TargetRole::Color, target)?;
                    check_color_target(op, &facts)?;
                    Ok(texture)
                },
            )?;
            self.new_render_recording(op, generation, texture, DEFAULT_CLEAR_COLOR, None)
        }

        /// 色と深度の描画先を引いて照らし、深度の添え物つきの記録先を作る。`create_render_encoder_with_depth` の本体。
        ///
        /// 2 つの handle の device の識別子を先に両方照らし、続けて表を色、深度の順に引く。
        /// 比較関数の写しは、ネイティブの資源を作る前に行う。
        fn try_create_render_encoder_with_depth(
            &self,
            op: &'static str,
            target: &RenderTargetHandle,
            depth_target: &RenderTargetHandle,
            clear_color: [f32; 4],
        ) -> Result<RenderEncoder, ContractError> {
            let (generation, (color, depth)) = offscreen_target_request(
                || self.check_not_lost(),
                || self.drive_and_generation(),
                || {
                    if target.__backend_device_id() != self.id
                        || depth_target.__backend_device_id() != self.id
                    {
                        return Err(ContractError::DeviceMismatch);
                    }
                    let (color_facts, color) =
                        self.lookup_render_target(op, TargetRole::Color, target)?;
                    let (depth_facts, depth) =
                        self.lookup_render_target(op, TargetRole::Depth, depth_target)?;
                    check_color_and_depth_targets(op, &color_facts, &depth_facts)?;
                    let Some(config) = depth_facts.depth else {
                        return Err(ContractError::InvalidArgument(format!(
                            "{op}: the depth render target has no depth configuration"
                        )));
                    };
                    let compare = metal_compare_function(config.compare, op)?;
                    Ok((
                        color,
                        DepthAttachmentInput {
                            texture: depth,
                            clear_value: config.clear_value,
                            write_enabled: config.write_enabled,
                            compare,
                        },
                    ))
                },
            )?;
            self.new_render_recording(op, generation, color, clear_color, Some(depth))
        }

        /// 色の添え物を消去・保存で設定した描画パスから、command buffer と render encoder を作って記録先の表に登録する。
        ///
        /// 投入も確定もせず、encoder は開いたまま表に置く（`Drop` が閉じる）。
        /// 失敗した場合は、作った資源を落とす。開いた encoder は `endEncoding` を呼んでから落とす。
        fn new_render_recording(
            &self,
            op: &'static str,
            generation: u64,
            color: Retained<ProtocolObject<dyn MTLTexture>>,
            clear_color: [f32; 4],
            depth: Option<DepthAttachmentInput>,
        ) -> Result<RenderEncoder, ContractError> {
            let descriptor = MTLRenderPassDescriptor::new();
            let attachment = color_attachment_zero(&descriptor);
            attachment.setTexture(Some(&color));
            attachment.setLoadAction(MTLLoadAction::Clear);
            attachment.setStoreAction(MTLStoreAction::Store);
            let [red, green, blue, alpha] = clear_color_f64(clear_color);
            attachment.setClearColor(MTLClearColor {
                red,
                green,
                blue,
                alpha,
            });
            let depth_state = match &depth {
                Some(input) => {
                    let attachment = descriptor.depthAttachment();
                    attachment.setTexture(Some(&input.texture));
                    attachment.setLoadAction(MTLLoadAction::Clear);
                    attachment.setStoreAction(MTLStoreAction::Store);
                    attachment.setClearDepth(f64::from(input.clear_value));
                    let stencil = MTLDepthStencilDescriptor::new();
                    stencil.setDepthCompareFunction(input.compare);
                    stencil.setDepthWriteEnabled(input.write_enabled);
                    let state = self
                        .device
                        .newDepthStencilStateWithDescriptor(&stencil)
                        .ok_or_else(|| ContractError::BackendFailure {
                            op: "newDepthStencilStateWithDescriptor",
                            backend: BACKEND,
                            detail: format!(
                                "{op}: newDepthStencilStateWithDescriptor returned None"
                            ),
                        })?;
                    Some(state)
                }
                None => None,
            };
            let command_buffer =
                self.queue
                    .commandBuffer()
                    .ok_or_else(|| ContractError::BackendFailure {
                        op: "commandBuffer",
                        backend: BACKEND,
                        detail: format!("{op}: commandBuffer returned None"),
                    })?;
            let encoder = command_buffer
                .renderCommandEncoderWithDescriptor(&descriptor)
                .ok_or_else(|| ContractError::BackendFailure {
                    op: RENDER_ENCODER_CALL,
                    backend: BACKEND,
                    detail: format!("{op}: {RENDER_ENCODER_CALL} returned None"),
                })?;
            if let Some(state) = &depth_state {
                encoder.setDepthStencilState(Some(state));
            }
            let recording = RenderRecording {
                command_buffer,
                encoder,
                color,
                depth: depth.map(|input| input.texture),
                depth_stencil: depth_state,
                #[cfg(test)]
                descriptor,
            };
            let inserted = self.lock_render_encoders().try_insert(recording);
            match inserted {
                Ok(id) => Ok(RenderEncoder::__backend_new(generation, id, self.id)),
                Err(rejected) => {
                    rejected.encoder.endEncoding();
                    Err(ContractError::BackendFailure {
                        op,
                        backend: BACKEND,
                        detail: "render encoder id space is exhausted".into(),
                    })
                }
            }
        }
    }

    /// 描画パスの記述子の色の添え物 0 を取る。
    #[cfg(feature = "graphics")]
    fn color_attachment_zero(
        descriptor: &MTLRenderPassDescriptor,
    ) -> Retained<MTLRenderPassColorAttachmentDescriptor> {
        // SAFETY: `objectAtIndexedSubscript` の前提は、渡す番号が色の添え物の配列の範囲に入ること。渡すのは定数の 0 で、
        // 配列の個数は、Apple の Metal Feature Set Tables の color render target の最大数で、どの GPU family も 8 なので
        // 範囲に入る。記述子は呼び出し元が直前に作ったもので、配列はこの関数の中だけで借りて読み、
        // ほかのスレッドや投入とは分け合わない。
        unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) }
    }

    /// 下位の API で render encoder を作る呼び出しの名前。失敗の値の `op` に載せる。
    #[cfg(feature = "graphics")]
    const RENDER_ENCODER_CALL: &str = "renderCommandEncoderWithDescriptor";

    /// 描画の記録先が開いたまま持つ render encoder の型。
    #[cfg(feature = "graphics")]
    type RenderEncoderObject = Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>;

    /// 記録先の表の項目。作った command buffer・render encoder・描画先のテクスチャを、記録先の寿命の間保つ。
    #[cfg(feature = "graphics")]
    #[allow(dead_code)]
    struct RenderRecording {
        command_buffer: CommandBuffer,
        encoder: RenderEncoderObject,
        color: Retained<ProtocolObject<dyn MTLTexture>>,
        depth: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
        depth_stencil: Option<Retained<ProtocolObject<dyn MTLDepthStencilState>>>,
        /// 試験専用。作った描画パスの記述子。製品のビルドには無い。
        #[cfg(test)]
        descriptor: Retained<MTLRenderPassDescriptor>,
    }

    /// 深度の添え物と depth-stencil 状態の設定に使う、表から引いた値。
    #[cfg(feature = "graphics")]
    struct DepthAttachmentInput {
        texture: Retained<ProtocolObject<dyn MTLTexture>>,
        clear_value: f32,
        write_enabled: bool,
        compare: MTLCompareFunction,
    }

    /// 照らし終えた描画先 1 つの内容。下位の形式は、Metal の画素の形式と用途。`new_target` はこの値だけを受ける。
    #[cfg(feature = "graphics")]
    type MetalTarget = CheckedTarget<(MTLPixelFormat, MTLTextureUsage)>;

    /// 描画先の表の項目。テクスチャと、作成のときの大きさ・深度の設定（保持するだけ）。
    #[cfg(feature = "graphics")]
    #[cfg_attr(not(test), allow(dead_code))]
    struct TargetEntry {
        texture: Retained<ProtocolObject<dyn MTLTexture>>,
        width: u32,
        height: u32,
        depth: Option<DepthConfig>,
    }

    /// 描画先の形式を Metal の画素の形式と用途に写す。写せない形式は `Unsupported`。
    #[cfg(feature = "graphics")]
    fn metal_target_format(
        format: TargetFormat,
        op: &'static str,
    ) -> Result<(MTLPixelFormat, MTLTextureUsage), ContractError> {
        Ok(match format {
            TargetFormat::Color(color) => (
                metal_color_format(color, op)?,
                MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead,
            ),
            TargetFormat::Depth(depth) => (
                metal_depth_format(depth, op)?,
                MTLTextureUsage::RenderTarget,
            ),
        })
    }

    #[cfg(feature = "graphics")]
    impl MetalDevice {
        /// テクスチャの表の錠を取る。表は壊れない更新だけなので、汚れていても中身を使う。
        fn lock_textures(
            &self,
        ) -> MutexGuard<'_, TargetTable<Retained<ProtocolObject<dyn MTLTexture>>>> {
            self.textures.lock().unwrap_or_else(|e| e.into_inner())
        }

        /// 計画のとおりの記述子でテクスチャを 1 つ作る。`create_texture` が使う。Metal が作れなかった場合は `None`。
        fn new_texture(
            &self,
            plan: &TexturePlan,
            pixel_format: MTLPixelFormat,
        ) -> Option<Retained<ProtocolObject<dyn MTLTexture>>> {
            let descriptor = MTLTextureDescriptor::new();
            descriptor.setTextureType(match plan.kind {
                TextureKind::D1 => MTLTextureType::Type1D,
                TextureKind::D2 => MTLTextureType::Type2D,
                TextureKind::D2Array => MTLTextureType::Type2DArray,
                TextureKind::D2Multisample => MTLTextureType::Type2DMultisample,
                TextureKind::D3 => MTLTextureType::Type3D,
            });
            descriptor.setPixelFormat(pixel_format);
            // SAFETY: 記述子の大きさ・奥行き・配列の長さ・mip の段数・サンプル数の 6 つの setter だけを呼ぶ。
            // 渡す値は `texture_plan` が返した値で、`validate_texture_descriptor` を通った記述子から作り、
            // どれも 1 以上・上限以下で、`usize` への変換は `try_from` で確かめた。記述子はこの関数の中だけで持つ。
            unsafe {
                descriptor.setWidth(plan.width);
                descriptor.setHeight(plan.height);
                descriptor.setDepth(plan.depth);
                descriptor.setArrayLength(plan.array_length);
                descriptor.setMipmapLevelCount(plan.mip_level_count);
                descriptor.setSampleCount(plan.sample_count);
            }
            descriptor.setStorageMode(if plan.usage.memoryless {
                MTLStorageMode::Memoryless
            } else {
                MTLStorageMode::Private
            });
            let mut usage = MTLTextureUsage::Unknown;
            if plan.usage.shader_read {
                usage |= MTLTextureUsage::ShaderRead;
            }
            if plan.usage.shader_write {
                usage |= MTLTextureUsage::ShaderWrite;
            }
            if plan.usage.render_target {
                usage |= MTLTextureUsage::RenderTarget;
            }
            if plan.usage.pixel_format_view {
                usage |= MTLTextureUsage::PixelFormatView;
            }
            descriptor.setUsage(usage);
            self.device.newTextureWithDescriptor(&descriptor)
        }
    }

    /// テクスチャの形式を Metal の形式に写す。`texture_plan` が受けた形式だけを呼び、ほかは `None`。
    #[cfg(feature = "graphics")]
    fn metal_texture_format(format: TextureFormat) -> Option<MTLPixelFormat> {
        use TextureFormat as F;
        let pixel_format = match format {
            F::R8Unorm => MTLPixelFormat::R8Unorm,
            F::R8Snorm => MTLPixelFormat::R8Snorm,
            F::R8Uint => MTLPixelFormat::R8Uint,
            F::R8Sint => MTLPixelFormat::R8Sint,
            F::R16Uint => MTLPixelFormat::R16Uint,
            F::R16Sint => MTLPixelFormat::R16Sint,
            F::R16Float => MTLPixelFormat::R16Float,
            F::Rg8Unorm => MTLPixelFormat::RG8Unorm,
            F::Rg8Snorm => MTLPixelFormat::RG8Snorm,
            F::Rg8Uint => MTLPixelFormat::RG8Uint,
            F::Rg8Sint => MTLPixelFormat::RG8Sint,
            F::R32Uint => MTLPixelFormat::R32Uint,
            F::R32Sint => MTLPixelFormat::R32Sint,
            F::R32Float => MTLPixelFormat::R32Float,
            F::Rg16Uint => MTLPixelFormat::RG16Uint,
            F::Rg16Sint => MTLPixelFormat::RG16Sint,
            F::Rg16Float => MTLPixelFormat::RG16Float,
            F::Rgba8Unorm => MTLPixelFormat::RGBA8Unorm,
            F::Rgba8UnormSrgb => MTLPixelFormat::RGBA8Unorm_sRGB,
            F::Rgba8Snorm => MTLPixelFormat::RGBA8Snorm,
            F::Rgba8Uint => MTLPixelFormat::RGBA8Uint,
            F::Rgba8Sint => MTLPixelFormat::RGBA8Sint,
            F::Bgra8Unorm => MTLPixelFormat::BGRA8Unorm,
            F::Bgra8UnormSrgb => MTLPixelFormat::BGRA8Unorm_sRGB,
            F::Rgb9e5Ufloat => MTLPixelFormat::RGB9E5Float,
            F::Rgb10a2Uint => MTLPixelFormat::RGB10A2Uint,
            F::Rgb10a2Unorm => MTLPixelFormat::RGB10A2Unorm,
            F::Rg11b10Ufloat => MTLPixelFormat::RG11B10Float,
            F::Rg32Uint => MTLPixelFormat::RG32Uint,
            F::Rg32Sint => MTLPixelFormat::RG32Sint,
            F::Rg32Float => MTLPixelFormat::RG32Float,
            F::Rgba16Uint => MTLPixelFormat::RGBA16Uint,
            F::Rgba16Sint => MTLPixelFormat::RGBA16Sint,
            F::Rgba16Float => MTLPixelFormat::RGBA16Float,
            F::Rgba32Uint => MTLPixelFormat::RGBA32Uint,
            F::Rgba32Sint => MTLPixelFormat::RGBA32Sint,
            F::Rgba32Float => MTLPixelFormat::RGBA32Float,
            F::Stencil8 => MTLPixelFormat::Stencil8,
            F::Depth16Unorm => MTLPixelFormat::Depth16Unorm,
            F::Depth24Plus | F::Depth32Float => MTLPixelFormat::Depth32Float,
            F::Depth24PlusStencil8 => MTLPixelFormat::Depth32Float_Stencil8,
            _ => return None,
        };
        Some(pixel_format)
    }

    /// 問合せの組の使えるかを `MTLDevice` に問う実物。
    struct MetalQueryProbe<'a>(&'a ProtocolObject<dyn MTLDevice>);

    impl QuerySetProbe for MetalQueryProbe<'_> {
        type CounterSet = Retained<ProtocolObject<dyn MTLCounterSet>>;

        fn supports_stage_boundary_sampling(&self) -> bool {
            self.0
                .supportsCounterSampling(MTLCounterSamplingPoint::AtStageBoundary)
        }

        fn timestamp_counter_set(&self) -> Option<Self::CounterSet> {
            // 名前の文字列で見分ける。定数の `MTLCommonCounterSetTimestamp` は外部の static で、読むと unsafe が増える。
            self.0
                .counterSets()?
                .to_vec()
                .into_iter()
                .find(|set| set.name().to_string() == "timestamp")
        }

        fn responds_to_timestamp_frequency(&self) -> bool {
            // 周波数の口は新しい OS にだけある。呼ぶ前に有無を確かめる。
            self.0.respondsToSelector(sel!(queryTimestampFrequency))
        }

        fn timestamp_frequency(&self) -> u64 {
            self.0.queryTimestampFrequency()
        }
    }

    impl MetalDevice {
        /// 問合せの組の表の錠を取る。表は壊れない更新だけなので、汚れていても中身を使う。
        fn lock_query_sets(&self) -> MutexGuard<'_, QuerySetTable<MetalSampleBuffer>> {
            self.query_sets.lock().unwrap_or_else(|e| e.into_inner())
        }

        /// timestamp の標本の入れ物を `count` 個分作る。storage は shared。失敗は種類だけを写して返す。
        fn new_counter_sample_buffer(
            &self,
            label: Option<&str>,
            count: u32,
        ) -> Result<MetalSampleBuffer, ContractError> {
            let set = self
                .timestamp_counter_set
                .as_ref()
                .ok_or(ContractError::Unsupported {
                    op: "create_query_set",
                    backend: BACKEND,
                })?;
            let descriptor = MTLCounterSampleBufferDescriptor::new();
            descriptor.setCounterSet(Some(set));
            descriptor.setStorageMode(MTLStorageMode::Shared);
            if let Some(label) = label {
                descriptor.setLabel(&NSString::from_str(label));
            }
            // SAFETY: `setSampleCount` に渡す個数は、`create_query_set` が `validate_query_set_count` を通した
            // 1 以上・上限以下の値で、`usize` への変換で値は変わらない。
            // 記述子 `MTLCounterSampleBufferDescriptor` はこの関数の中だけで持ち、device は `self` が保つので生きている。
            unsafe { descriptor.setSampleCount(count as usize) };
            self.device
                .newCounterSampleBufferWithDescriptor_error(&descriptor)
                .map_err(|error| SampleBufferFailure::from_code(error.code()).into_error())
        }
    }

    impl QuerySetOps for MetalDevice {
        /// ロスト・個数・種類・捕捉の順に照らしてから、`Timestamp` の組を 1 つ作る。
        ///
        /// 下位を呼ぶのは、照らしを全部通った後の 1 回だけ。作れなかったときと識別子が尽きたときは表を変えない。
        fn create_query_set(
            &self,
            desc: &QuerySetDescriptor<'_>,
        ) -> Result<QuerySetHandle, ContractError> {
            let generation = Cell::new(0);
            let id = create_query_set_with(
                desc,
                || {
                    self.check_not_lost()?;
                    generation.set(self.current_generation());
                    Ok(())
                },
                &self.query_support,
                |label, count| self.new_counter_sample_buffer(label, count),
                |sample_buffer| {
                    self.lock_query_sets()
                        .try_insert(QuerySetEntry {
                            sample_buffer,
                            generation: generation.get(),
                            in_flight: InFlightUses::default(),
                        })
                        .map_err(|entry| entry.sample_buffer)
                },
            )?;
            Ok(QuerySetHandle::__backend_new(
                generation.get(),
                id,
                self.id,
                desc.ty,
                desc.count,
            ))
        }

        /// 書き込みは `Unsupported`。
        fn write_timestamp(
            &self,
            _encoder: &mut CommandEncoder,
            _query_set: &QuerySetHandle,
            _query_index: u32,
        ) -> Result<(), ContractError> {
            Err(ContractError::Unsupported {
                op: "write_timestamp",
                backend: BACKEND,
            })
        }

        /// 解決は `Unsupported`。
        fn resolve_query_set(
            &self,
            _encoder: &mut CommandEncoder,
            _query_set: &QuerySetHandle,
            _first_query: u32,
            _query_count: u32,
            _destination: &BufferHandle,
            _destination_offset: u64,
        ) -> Result<(), ContractError> {
            Err(ContractError::Unsupported {
                op: "resolve_query_set",
                backend: BACKEND,
            })
        }

        /// この device の組を表から外す。別の device・表に無い・世代違いは何もしない。
        /// 使った投入が終わっていない間は、手放しを遅らせて回収の点で手放す。
        fn destroy(&self, query_set: QuerySetHandle) {
            if query_set.__backend_device_id() != self.id {
                return;
            }
            let released = {
                let mut sets = self.lock_query_sets();
                let subs = self.lock_submissions();
                sets.destroy(
                    query_set.__backend_id(),
                    query_set.__backend_generation(),
                    |uses| uses.in_use(|sequence| subs.is_finished(sequence, group_state)),
                )
            };
            drop(released);
        }

        /// 刻み 1 つのナノ秒。ロストの後は `DeviceLost`、使えないときと周期が分からないときは `Unsupported`。
        fn timestamp_period(&self) -> Result<f64, ContractError> {
            self.check_not_lost()?;
            query_period(&self.query_support)
        }
    }

    /// テクスチャを作る操作。作成とテクスチャの破棄の口を持ち、view の破棄は何もしない。サンプラーは作らない。
    #[cfg(feature = "graphics")]
    impl TextureOps for MetalDevice {
        /// ロストの照らし、作成の計画（`texture_plan`）、形式の写しの順に Metal を呼ぶ前に照らし、テクスチャを 1 つ作る。
        ///
        /// ロストの後は `DeviceLost`。計画のエラーはそのまま返す。2 以上のサンプル数を device が受けないときと、
        /// 写し先の無い形式は `Unsupported`。Metal が作れなかった場合と識別子が尽きた場合は
        /// `AllocationFailed`（mip 0 の全部の層・サンプルのバイト数）。handle は記述子の値をそのまま持つ。
        fn create_texture(
            &self,
            desc: &TextureDescriptor<'_>,
        ) -> Result<TextureHandle, ContractError> {
            self.check_not_lost()?;
            let generation = self.current_generation();
            let apple_family = self.capabilities.as_ref().and_then(|c| c.apple_family);
            let plan = texture_plan(desc, self.limits.max_texture_size, apple_family)?;
            let unsupported = || ContractError::Unsupported {
                op: "create_texture",
                backend: BACKEND,
            };
            if plan.sample_count > 1 && !self.device.supportsTextureSampleCount(plan.sample_count) {
                return Err(unsupported());
            }
            let pixel_format = metal_texture_format(desc.format).ok_or_else(unsupported)?;
            let failed = || ContractError::AllocationFailed {
                requested_bytes: plan.requested_bytes,
            };
            let texture = self.new_texture(&plan, pixel_format).ok_or_else(failed)?;
            let id = self.lock_textures().insert(texture).ok_or_else(failed)?;
            Ok(TextureHandle::__backend_new(generation, id, self.id, desc))
        }

        fn destroy_texture(&self, texture: TextureHandle) {
            // 別の device の handle は無視する。自分の表から外すと、テクスチャは最後の参照が落ちて解放される。
            if texture.__backend_device_id() != self.id {
                return;
            }
            let removed = self.lock_textures().remove(texture.__backend_id());
            drop(removed);
        }

        fn destroy_view<'t>(&self, view: TextureView<'t>) {
            let _ = view;
        }

        fn create_sampler(
            &self,
            _desc: &SamplerDescriptor<'_>,
        ) -> Result<SamplerHandle, ContractError> {
            Err(ContractError::Unsupported {
                op: "create_sampler",
                backend: BACKEND,
            })
        }
    }

    #[cfg(feature = "graphics")]
    impl GraphicsOps for MetalDevice {
        /// 頂点とフラグメントの MSL から、色の添え物 0 が `RGBA8Unorm`・深度なしの描画のパイプラインを作る（TASK-842 のポインタ）。
        ///
        /// 受け付ける入力は `create_pipeline` と同じ MSL の 4 つで、2 つの段で variant が違ってもよい。入力の分類・`layout.slots` と
        /// function constant の重複の検査は、両方の段とも Metal の API を呼ぶ前に行う。MSL の失敗と、段と種類の合わない関数は
        /// `ArtifactRejected { kind: "msl" }`、状態の作成の失敗は `ArtifactRejected { kind: "render-pipeline" }`。
        /// `layout` は検査したうえで写しを表に持つだけで、シェーダーの引数とは突き合わせない。
        /// ロストの後は、入力を照らす前に、呼んだ時点の世代を載せた `DeviceLost` を返す。
        fn create_render_pipeline(
            &self,
            vs: PipelineInput<'_>,
            fs: PipelineInput<'_>,
            layout: &BindingLayout,
        ) -> Result<PipelineHandle, ContractError> {
            self.new_render_pipeline("create_render_pipeline", &vs, &fs, layout, None)
        }

        /// `create_render_pipeline` と同じ手順で、深度の形式も作成の時点で指定した描画のパイプラインを作る。
        ///
        /// 渡せる深度の形式は `Depth32Float`（`DepthFormat` の値はこの 1 つ）。
        fn create_render_pipeline_with_depth(
            &self,
            vs: PipelineInput<'_>,
            fs: PipelineInput<'_>,
            layout: &BindingLayout,
            depth_format: DepthFormat,
        ) -> Result<PipelineHandle, ContractError> {
            self.new_render_pipeline(
                "create_render_pipeline_with_depth",
                &vs,
                &fs,
                layout,
                Some(depth_format),
            )
        }

        /// 能力の要求の宣言をまとめて device の能力に照らし、不足なら Metal の API を呼ぶ前に最初の 1 件の
        /// `CapabilityInsufficient` を返す。通れば、まとめた要求の列を持つ handle を返す。
        /// 順はロスト、宣言、入力、能力（TASK-176 のポインタ）。
        fn create_render_pipeline_with_requirements(
            &self,
            vs: PipelineInput<'_>,
            fs: PipelineInput<'_>,
            layout: &BindingLayout,
            requirements: &[Requirement],
        ) -> Result<PipelineHandle, ContractError> {
            self.new_render_pipeline_requiring(
                "create_render_pipeline",
                &vs,
                &fs,
                layout,
                None,
                requirements,
            )
        }

        /// `create_render_pipeline_with_requirements` と同じ順で、深度の形式も指定して作る。
        fn create_render_pipeline_with_depth_and_requirements(
            &self,
            vs: PipelineInput<'_>,
            fs: PipelineInput<'_>,
            layout: &BindingLayout,
            depth_format: DepthFormat,
            requirements: &[Requirement],
        ) -> Result<PipelineHandle, ContractError> {
            self.new_render_pipeline_requiring(
                "create_render_pipeline_with_depth",
                &vs,
                &fs,
                layout,
                Some(depth_format),
                requirements,
            )
        }

        /// 色の描画先（2 次元・Private・mip 1・サンプル 1。用途は RenderTarget と ShaderRead）を 1 つ作る。
        ///
        /// ロストの後は、幅・高さを照らす前に、呼んだ時点の世代を載せた `DeviceLost`。
        /// 幅・高さが 0 または `limits().max_texture_size` 超えは、Metal を呼ぶ前に `InvalidArgument`。
        /// 未知の形式は `Unsupported`。Metal が作れなかった場合と識別子が尽きた場合は、
        /// 形式の 1 画素のバイト数 × 幅 × 高さを載せた `AllocationFailed`。失敗したときは描画先の表に項目を残さない。
        fn create_offscreen_target(
            &self,
            width: u32,
            height: u32,
            format: PixelFormat,
        ) -> Result<RenderTargetHandle, ContractError> {
            let op = "create_offscreen_target";
            let max = self.limits.max_texture_size;
            let (generation, color) = offscreen_target_request(
                || self.check_not_lost(),
                || self.drive_and_generation(),
                || {
                    MetalTarget::color((width, height), max, format, |format| {
                        metal_target_format(format, op)
                    })
                },
            )?;
            self.new_target(generation, &color, None)
        }

        /// 色と深度（Private・RenderTarget）の描画先の組を作る。色は `create_offscreen_target` と同じ形で、2 つの handle の世代は同じ。
        ///
        /// ロスト・大きさ・形式は、どちらの Metal の呼び出しよりも前に照らす。順と値は `create_offscreen_target` と同じ。
        /// 深度の作成に失敗したら、色を表から外してから、深度の形式のバイト数の `AllocationFailed` を返す。
        fn create_offscreen_target_with_depth(
            &self,
            width: u32,
            height: u32,
            color_format: PixelFormat,
            depth: DepthConfig,
        ) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> {
            let op = "create_offscreen_target_with_depth";
            let max = self.limits.max_texture_size;
            let depth_config = depth;
            let (generation, (color, depth)) = offscreen_target_request(
                || self.check_not_lost(),
                || self.drive_and_generation(),
                || {
                    MetalTarget::color_and_depth(
                        (width, height),
                        max,
                        color_format,
                        depth.format,
                        |format| metal_target_format(format, op),
                    )
                },
            )?;
            create_pair_or_release(
                || self.new_target(generation, &color, None),
                |_color| self.new_target(generation, &depth, Some(depth_config)),
                |color| {
                    let removed = self.lock_targets().remove(color.__backend_id());
                    drop(removed);
                },
            )
        }

        fn destroy_offscreen_target(&self, target: RenderTargetHandle) {
            // 別の device の handle は無視する。自分の表から外すと、テクスチャは最後の参照が落ちて解放される。
            if target.__backend_device_id() != self.id {
                return;
            }
            let removed = self.lock_targets().remove(target.__backend_id());
            drop(removed);
        }

        fn create_render_encoder(&self, target: &RenderTargetHandle) -> RenderEncoder {
            match self.try_create_render_encoder("create_render_encoder", target) {
                Ok(encoder) => encoder,
                Err(error) => self.rejected_render_encoder(error),
            }
        }

        fn create_render_encoder_with_depth(
            &self,
            target: &RenderTargetHandle,
            depth_target: &RenderTargetHandle,
            clear_color: [f32; 4],
        ) -> RenderEncoder {
            match self.try_create_render_encoder_with_depth(
                "create_render_encoder_with_depth",
                target,
                depth_target,
                clear_color,
            ) {
                Ok(encoder) => encoder,
                Err(error) => self.rejected_render_encoder(error),
            }
        }

        fn draw(
            &self,
            _encoder: &mut RenderEncoder,
            _pipeline: &PipelineHandle,
            _vertex_buffer: &BufferHandle,
            _vertex_count: u32,
        ) -> Result<(), ContractError> {
            graphics_unsupported("draw")
        }

        fn draw_ex(
            &self,
            _encoder: &mut RenderEncoder,
            _pipeline: &PipelineHandle,
            _vertex_buffer: &BufferHandle,
            _vertex_count: u32,
            _vertex_constants: &[ConstantBinding<'_>],
        ) -> Result<(), ContractError> {
            graphics_unsupported("draw_ex")
        }

        fn set_pipeline(
            &self,
            _encoder: &mut RenderEncoder,
            _pipeline: &PipelineHandle,
        ) -> Result<(), ContractError> {
            graphics_unsupported("set_pipeline")
        }

        fn set_vertex_buffer(
            &self,
            _encoder: &mut RenderEncoder,
            _slot: u32,
            _buffer: &BufferHandle,
            _offset: u64,
            _size: Option<u64>,
        ) -> Result<(), ContractError> {
            graphics_unsupported("set_vertex_buffer")
        }

        fn set_index_buffer(
            &self,
            _encoder: &mut RenderEncoder,
            _buffer: &BufferHandle,
            _format: IndexFormat,
            _offset: u64,
            _size: Option<u64>,
        ) -> Result<(), ContractError> {
            graphics_unsupported("set_index_buffer")
        }

        fn set_immediates(
            &self,
            _encoder: &mut RenderEncoder,
            _offset: u32,
            _data: &[u8],
        ) -> Result<(), ContractError> {
            graphics_unsupported("set_immediates")
        }

        fn set_viewport(
            &self,
            _encoder: &mut RenderEncoder,
            _viewport: Viewport,
        ) -> Result<(), ContractError> {
            graphics_unsupported("set_viewport")
        }

        fn set_scissor_rect(
            &self,
            _encoder: &mut RenderEncoder,
            _rect: ScissorRect,
        ) -> Result<(), ContractError> {
            graphics_unsupported("set_scissor_rect")
        }

        fn set_blend_constant(
            &self,
            _encoder: &mut RenderEncoder,
            _color: [f32; 4],
        ) -> Result<(), ContractError> {
            graphics_unsupported("set_blend_constant")
        }

        fn set_stencil_reference(
            &self,
            _encoder: &mut RenderEncoder,
            _reference: u32,
        ) -> Result<(), ContractError> {
            graphics_unsupported("set_stencil_reference")
        }

        fn draw_mesh_tasks(
            &self,
            _encoder: &mut RenderEncoder,
            _group_count: [u32; 3],
        ) -> Result<(), ContractError> {
            graphics_unsupported("draw_mesh_tasks")
        }

        fn draw_mesh_tasks_indirect(
            &self,
            _encoder: &mut RenderEncoder,
            _indirect: &BufferHandle,
            _indirect_offset: u64,
        ) -> Result<(), ContractError> {
            graphics_unsupported("draw_mesh_tasks_indirect")
        }

        fn multi_draw_mesh_tasks_indirect(
            &self,
            _encoder: &mut RenderEncoder,
            _indirect: &BufferHandle,
            _indirect_offset: u64,
            _count: u32,
        ) -> Result<(), ContractError> {
            graphics_unsupported("multi_draw_mesh_tasks_indirect")
        }

        fn multi_draw_mesh_tasks_indirect_count(
            &self,
            _encoder: &mut RenderEncoder,
            _indirect: &BufferHandle,
            _indirect_offset: u64,
            _count_buffer: &BufferHandle,
            _count_offset: u64,
            _max_count: u32,
        ) -> Result<(), ContractError> {
            graphics_unsupported("multi_draw_mesh_tasks_indirect_count")
        }

        fn insert_debug_marker(
            &self,
            _encoder: &mut RenderEncoder,
            _label: &str,
        ) -> Result<(), ContractError> {
            graphics_unsupported("insert_debug_marker")
        }

        fn push_debug_group(
            &self,
            _encoder: &mut RenderEncoder,
            _label: &str,
        ) -> Result<(), ContractError> {
            graphics_unsupported("push_debug_group")
        }

        fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> {
            graphics_unsupported("pop_debug_group")
        }

        fn submit_render(
            &self,
            _encoder: RenderEncoder,
            _wait: &[ImportedSemaphoreHandle],
        ) -> Result<SubmitToken, ContractError> {
            graphics_unsupported("submit_render")
        }

        fn copy_target_to_buffer(
            &self,
            _encoder: &mut CommandEncoder,
            _target: &RenderTargetHandle,
            _dst: &BufferHandle,
            _dst_offset: u64,
        ) -> Result<(), ContractError> {
            graphics_unsupported("copy_target_to_buffer")
        }
    }

    impl MemoryOps for MetalDevice {
        /// 記録先にバッファ間のコピーを積む。投入が blit encoder に積む。
        ///
        /// 照らす順は、ロスト・記録先（この device の開いている表）・device・表と世代と大きさ・用途・範囲・整列・
        /// 同じバッファの拒否・長さ 0。長さ 0 は何も記録せず `Ok(())`。拒否は記録先・表・バッファを変えない。
        fn copy_buffer_to_buffer(
            &self,
            encoder: &mut CommandEncoder,
            src: &BufferHandle,
            src_offset: u64,
            dst: &BufferHandle,
            dst_offset: u64,
            size: u64,
        ) -> Result<(), ContractError> {
            self.check_not_lost()?;
            self.ensure_encoder_open(encoder)?;
            let (src_operand, dst_operand) = {
                let buffers = self.lock_buffers();
                (
                    self.transfer_operand(&buffers, src),
                    self.transfer_operand(&buffers, dst),
                )
            };
            let Some(record) =
                check_copy_record(src_operand, src_offset, dst_operand, dst_offset, size)?
            else {
                return Ok(());
            };
            self.open.record(encoder.__backend_id(), record)?;
            encoder.__backend_record();
            Ok(())
        }

        /// 記録先にバッファの 0 埋めを積む。投入が blit encoder に積む。
        ///
        /// 照らす順は、ロスト・記録先・device・表と世代と大きさ・用途（`UPLOAD`）・範囲・整列・長さ 0。
        /// 長さ 0 は何も記録せず `Ok(())`。拒否は記録先・表・バッファを変えない。
        fn clear_buffer(
            &self,
            encoder: &mut CommandEncoder,
            buffer: &BufferHandle,
            offset: u64,
            size: u64,
        ) -> Result<(), ContractError> {
            self.check_not_lost()?;
            self.ensure_encoder_open(encoder)?;
            let operand = {
                let buffers = self.lock_buffers();
                self.transfer_operand(&buffers, buffer)
            };
            let Some(record) = check_clear_record(operand, offset, size)? else {
                return Ok(());
            };
            self.open.record(encoder.__backend_id(), record)?;
            encoder.__backend_record();
            Ok(())
        }

        /// shared の storage でバッファを確保する。
        ///
        /// 長さ 0 と上限（`limits().max_buffer_bytes`）超えは `InvalidArgument`。
        /// 返すハンドルの `size`・`usage` は、受けた `byte_len`・`usage`。
        fn allocate(
            &self,
            byte_len: u64,
            usage: BufferUsage,
        ) -> Result<BufferHandle, ContractError> {
            self.check_not_lost()?;
            // 駆動は利用者の callback を呼ぶので、再入のロストで世代が動き得る。払い出しの世代は駆動の後に読む。
            let generation = self.drive_and_generation();
            self.check_not_lost()?;
            self.release_finished();
            validate_allocation_request(byte_len, self.limits.max_buffer_bytes)?;
            let failed = || ContractError::AllocationFailed {
                requested_bytes: byte_len,
            };
            let length = usize::try_from(byte_len).map_err(|_| failed())?;
            let mut buffers = self.lock_buffers();
            // ハンドルの識別子は再利用しない。解放済みのハンドルが新しい利用者のバッファに当たらないようにする。
            // 一覧から取る前に払い出すので、あふれて失敗しても一覧のバッファは減らない。
            let id = buffers.next_id;
            buffers.next_id = id.checked_add(1).ok_or_else(failed)?;
            // 同じ `byte_len` の再利用の一覧にあれば、それを使う（中身は一覧に入れる前に 0 にしてある）。
            // 無ければ Metal のバッファを新しく作る（確保 API が全バイトを 0 にする）。
            let (slot, buffer) = match buffers.pool.take(byte_len) {
                Some(pooled) => pooled,
                None => {
                    // 錠を放してから確保し、取り直す。
                    drop(buffers);
                    #[cfg(test)]
                    self.native_allocation_calls.fetch_add(1, Ordering::SeqCst);
                    let buffer = self
                        .device
                        .newBufferWithLength_options(length, MTLResourceOptions::StorageModeShared)
                        .ok_or_else(failed)?;
                    buffers = self.lock_buffers();
                    let slot = buffers.next_slot;
                    buffers.next_slot = slot.checked_add(1).ok_or_else(failed)?;
                    (slot, buffer)
                }
            };
            buffers.map.insert(
                id,
                BufferEntry {
                    buffer,
                    slot,
                    generation,
                    in_flight: InFlightUses::default(),
                    usage,
                    allocation_len: byte_len,
                },
            );
            Ok(BufferHandle::__backend_new(
                generation, id, self.id, byte_len, usage,
            ))
        }

        /// `bytes` を `dst` の `dst_offset` から書き込む。範囲の検査に当たると、バッファの内容を変えずに返す。
        ///
        /// 記録した用途に `UPLOAD` が無いバッファ（長さ 0 の書き込みを含む）は `InvalidArgument` で、内容を変えない。
        /// 使った投入が 1 つでも終わっていないバッファも `InvalidArgument` で、内容を変えない。
        fn upload(
            &self,
            dst: &BufferHandle,
            dst_offset: u64,
            bytes: &[u8],
        ) -> Result<(), ContractError> {
            self.check_not_lost()?;
            self.with_buffer(dst, |entry| {
                let len = u64::try_from(bytes.len()).map_err(|_| {
                    ContractError::InvalidArgument("data length does not fit u64".into())
                })?;
                // 用途・使用中・範囲の順に照らし、通れば書く（範囲は書く側でも照らす）。
                // 使用中の判定は用途を通ったときだけ呼ぶ。
                usage_access_range(
                    "upload",
                    UsageRole::UploadDestination,
                    entry.usage,
                    || self.check_not_in_use(entry).is_err(),
                    dst_offset,
                    len,
                    entry.allocation_len,
                )?;
                write_range(entry, dst_offset, bytes)
            })
        }

        /// `src` の `src_offset` から `byte_len` バイトを読み出す。待たずに返る。
        ///
        /// 記録した用途に `DOWNLOAD` が無いバッファ（長さ 0 の読み出しを含む）は `InvalidArgument` で、読まない。
        /// 使った投入が 1 つでも終わっていないバッファも `InvalidArgument` で、読まない。
        #[cfg(feature = "native-blocking-wait")]
        fn download_blocking(
            &self,
            src: &BufferHandle,
            src_offset: u64,
            byte_len: u64,
        ) -> Result<Vec<u8>, ContractError> {
            self.read_range("download_blocking", src, src_offset, byte_len)
        }

        /// 読み出してから、その場で `callback` を 1 回だけ呼ぶ。失敗も `callback` に渡す。
        ///
        /// 記録した用途に `DOWNLOAD` が無いバッファ（長さ 0 の読み出しを含む）は `InvalidArgument` を渡し、読まない。
        /// 使った投入が 1 つでも終わっていないバッファも `InvalidArgument` を渡し、読まない。
        fn download_async(
            &self,
            src: &BufferHandle,
            src_offset: u64,
            byte_len: u64,
            callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
        ) {
            callback(self.read_range("download_async", src, src_offset, byte_len));
        }

        /// この device のハンドルなら、表から外す。使った投入が全部終わっていれば（使った投入が無い場合を含む）、
        /// 全バイトを 0 にしてから再利用の一覧へ回す。終わっていなければ、解放の保留の一覧に置き、ゼロ化も一覧への回しもしない。
        ///
        /// 保留のバッファは、投入が終わった後の回収で、同じ流れ（ゼロ化してから一覧へ回す）に乗る。
        /// 一覧が上限（件数・大きさの合計）に達していれば、ゼロ化せずに解放する。ゼロ化に失敗したバッファも
        /// 一覧に入れず解放する（以前の内容を次の `allocate` の利用者に見せない側に倒す）。
        /// 一覧に入ったバッファは device の Drop まで保持される（合計の上限は 64 MiB）。
        /// 別の device のハンドルは何もしない（同じ識別子を持つ自 device のバッファを巻き込まない）。
        /// 照合は device の今の世代ではなく、表の項目を払い出したときの世代と比べるので、ロストの後でもロスト前のハンドルで解放できる。
        fn free(&self, buffer: BufferHandle) {
            if buffer.__backend_device_id() != self.id {
                return;
            }
            let entry = {
                let mut buffers = self.lock_buffers();
                // ロストの後でも、払い出したときの世代と一致するハンドルなら外して解放する（device の世代とは比べない）。
                let removed = remove_issued(
                    &mut buffers.map,
                    buffer.__backend_id(),
                    buffer.__backend_generation(),
                    |entry| entry.generation,
                );
                let Some(mut entry) = removed else {
                    return;
                };
                // 錠の順は表 → 投入済みの表。
                let in_use = {
                    let subs = self.lock_submissions();
                    entry
                        .in_flight
                        .in_use(|used| subs.is_finished(used, group_state))
                };
                if in_use {
                    let uses = std::mem::take(&mut entry.in_flight);
                    buffers.pending.push(uses, entry);
                    return;
                }
                entry
            };
            self.retire_entry(entry);
        }

        /// 解放の保留の一覧にあるバッファの数を `Some` で返す。
        ///
        /// 1 つの投入が参照するバッファも 1 つずつ数え、回収の点で一覧から外れるまで数える。
        /// 数を読むだけでは一覧から外さない（TASK-320）。
        fn pending_release_count(&self) -> Option<u64> {
            Some(u64::try_from(self.lock_buffers().pending.len()).unwrap_or(u64::MAX))
        }
    }

    /// `compile_options` が計画をオプションに書くことの確認。device には触らない。
    #[cfg(test)]
    mod compile_options_tests {
        use super::{
            CompilePlan, MTLCompileOptions, MTLMathFloatingPointFunctions, MTLMathMode,
            compile_options,
        };
        use objc2::runtime::NSObjectProtocol;
        use objc2::sel;

        #[test]
        fn default_plan_gives_no_options() {
            assert!(matches!(compile_options(CompilePlan::default()), Ok(None)));
        }

        #[test]
        fn plan_is_written_to_the_options_and_language_version_is_left_alone() {
            let baseline = MTLCompileOptions::new();
            for selector in [
                sel!(mathMode),
                sel!(mathFloatingPointFunctions),
                sel!(languageVersion),
                sel!(setMathMode:),
                sel!(setMathFloatingPointFunctions:),
            ] {
                assert!(
                    baseline.respondsToSelector(selector),
                    "MTLCompileOptions does not respond to {selector:?}"
                );
            }
            let plans = [(true, false), (false, true), (true, true)];
            for (safe_math, precise_functions) in plans {
                let plan = CompilePlan {
                    safe_math,
                    precise_functions,
                };
                let options = compile_options(plan)
                    .expect("options")
                    .expect("non-default plan gives options");
                let expected_math = if safe_math {
                    MTLMathMode::Safe
                } else {
                    baseline.mathMode()
                };
                let expected_functions = if precise_functions {
                    MTLMathFloatingPointFunctions::Precise
                } else {
                    baseline.mathFloatingPointFunctions()
                };
                assert_eq!(options.mathMode(), expected_math, "{plan:?}");
                assert_eq!(
                    options.mathFloatingPointFunctions(),
                    expected_functions,
                    "{plan:?}"
                );
                assert_eq!(options.languageVersion(), baseline.languageVersion());
            }
        }
    }

    /// `set_constant` が unsafe の呼び出しの前に行う検査の確認（TASK-773 のポインタ）。
    ///
    /// `create_pipeline` からは `prepare_constants` が先に範囲外の番号を拒み、長さの合うバイト列だけを渡すので、
    /// `set_constant` の拒否の枝には届かない。ここでは関数を直に呼ぶ。`MTLFunctionConstantValues` は device なしで
    /// 作れる値の入れ物で、device には触らない。値が特殊化に届くことは `device_tests::dispatch` が確かめる。
    #[cfg(test)]
    mod set_constant_tests {
        use super::{ConstantKind, ContractError, MTLFunctionConstantValues, set_constant};
        use fandhe_silicon_core::capability::BackendKind;

        /// 種別と、その種別の長さに合う値のバイト列。
        fn valid_values() -> [(ConstantKind, Vec<u8>); 3] {
            [
                (ConstantKind::UInt, u32::MAX.to_ne_bytes().to_vec()),
                (ConstantKind::Bool, vec![0]),
                (ConstantKind::Bool, vec![1]),
            ]
        }

        #[test]
        fn an_index_past_65535_is_invalid_argument() {
            let values = MTLFunctionConstantValues::new();
            for (kind, bytes) in valid_values() {
                for index in [65536, u32::MAX] {
                    match set_constant(&values, index, kind, &bytes) {
                        Err(ContractError::InvalidArgument(message)) => assert_eq!(
                            message,
                            format!("function constant index out of range: {index} (max 65535)")
                        ),
                        other => panic!("{kind:?} index {index}: {other:?}"),
                    }
                }
            }
        }

        #[test]
        fn both_ends_of_the_index_range_are_accepted() {
            let values = MTLFunctionConstantValues::new();
            for (kind, bytes) in valid_values() {
                for index in [0, 65535] {
                    let r = set_constant(&values, index, kind, &bytes);
                    assert!(r.is_ok(), "{kind:?} index {index}: {r:?}");
                }
            }
        }

        #[test]
        fn a_byte_length_that_differs_from_the_kind_is_a_backend_failure() {
            let values = MTLFunctionConstantValues::new();
            let cases = [
                (ConstantKind::UInt, [0_usize, 1, 3, 5, 8]),
                (ConstantKind::Bool, [0, 2, 3, 4, 8]),
            ];
            for (kind, lengths) in cases {
                for len in lengths {
                    match set_constant(&values, 0, kind, &vec![1; len]) {
                        Err(ContractError::BackendFailure {
                            op,
                            backend,
                            detail,
                        }) => {
                            assert_eq!(op, "create_pipeline");
                            assert_eq!(backend, BackendKind::Metal);
                            assert_eq!(detail, "function constant size does not match its type");
                        }
                        other => panic!("{kind:?} length {len}: {other:?}"),
                    }
                }
            }
        }
    }

    /// `metal_data_type` の写しの確認。device には触らない。
    #[cfg(test)]
    mod reflection_type_tests {
        use super::{MTLDataType, ReflectedDataType, metal_data_type};

        #[test]
        fn the_six_mapped_types_are_copied() {
            assert_eq!(
                metal_data_type(MTLDataType::Float),
                ReflectedDataType::Float
            );
            assert_eq!(metal_data_type(MTLDataType::Half), ReflectedDataType::Half);
            assert_eq!(metal_data_type(MTLDataType::UInt), ReflectedDataType::UInt);
            assert_eq!(metal_data_type(MTLDataType::Int), ReflectedDataType::Int);
            assert_eq!(metal_data_type(MTLDataType::Bool), ReflectedDataType::Bool);
            assert_eq!(
                metal_data_type(MTLDataType::Struct),
                ReflectedDataType::Struct
            );
        }

        #[test]
        fn a_type_outside_the_table_keeps_its_raw_value() {
            assert_eq!(
                metal_data_type(MTLDataType::Float4),
                ReflectedDataType::Other(u64::try_from(MTLDataType::Float4.0).unwrap())
            );
        }
    }

    /// 検証の報告の受け口の型の照らし。device には触らない（TASK-595）。
    #[cfg(test)]
    mod validation_intake_tests {
        use super::*;

        #[test]
        fn the_metal_device_takes_a_validation_callback() {
            fn takes<T: ValidationIntake>() {}
            takes::<MetalDevice>();
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// `allocate` の前段の検査の境界。device には触らない。
        const LIMIT: u64 = 1024;

        #[test]
        fn zero_length_is_invalid_argument() {
            let r = validate_allocation_request(0, LIMIT);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
        }

        #[test]
        fn zero_length_is_rejected_even_when_the_limit_is_zero() {
            let r = validate_allocation_request(0, 0);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
        }

        #[test]
        fn one_byte_and_the_limit_itself_pass() {
            assert!(validate_allocation_request(1, LIMIT).is_ok());
            assert!(validate_allocation_request(LIMIT, LIMIT).is_ok());
        }

        #[test]
        fn one_past_the_limit_is_invalid_argument() {
            let r = validate_allocation_request(LIMIT + 1, LIMIT);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
        }

        /// キーの版の欄に使う OS の版の文字列は空でなく、2 回読んで同じ。device には触らない。
        #[test]
        fn os_version_string_for_the_cache_key_is_not_empty_and_stable() {
            let read = || {
                NSProcessInfo::processInfo()
                    .operatingSystemVersionString()
                    .to_string()
            };
            let a = read();
            assert!(!a.is_empty());
            assert_eq!(a, read());
        }
    }

    /// device に触る試験専用の数の口の確認。実機の回でだけ流す。
    #[cfg(test)]
    mod device_tests {
        use super::*;
        use crate::backend_metal::POOL_MAX_ENTRIES;
        use fandhe_silicon_core::execution::{
            FunctionConstant, FunctionConstantValue, MslFloatFunctions, MslMathMode,
        };

        fn new_device() -> MetalDevice {
            // 具体型で数の口を読むため、`request_with` を通さず同じ手順で作る。
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        /// reflection 付きの生成が表を変えずに値を返すことの確認（ART-89 のポインタ）。
        mod reflection {
            use super::*;
            use crate::backend_metal::expected_data_type;
            use crate::backend_metal::{ReflectedBuffer, ReflectedSize};
            use fandhe_silicon_core::execution::DType;

            const ONE_FLOAT_BUFFER: &str = "#include <metal_stdlib>\nusing namespace metal;\nkernel void k(device float* a [[buffer(0)]]) { a[0] = 1.0f; }\n";

            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn reflect_function_reads_one_float_buffer_and_leaves_the_table_alone() {
                let device = new_device();
                let layout = BindingLayout::new(vec![0]);
                let function = device
                    .compile_function(
                        &PipelineInput::Msl {
                            source: ONE_FLOAT_BUFFER,
                            entry_point: "k",
                        },
                        &layout,
                    )
                    .expect("compile");
                let before = device.lock_pipelines().map.len();
                let (state, reflection) = device.reflect_function(&function).expect("reflect");
                assert_eq!(
                    reflection,
                    PipelineReflection {
                        argument_count: 1,
                        buffers: vec![ReflectedBuffer {
                            slot: 0,
                            size: ReflectedSize::Bytes(4),
                            data_type: ReflectedDataType::Float,
                        }],
                    }
                );
                assert_eq!(device.lock_pipelines().map.len(), before);
                let handle = device.register_pipeline(state, &layout).expect("register");
                assert_eq!(device.lock_pipelines().map.len(), before + 1);
                assert_eq!(handle.__backend_device_id(), device.id);
            }

            const GEMM_KERNEL: &str = "#include <metal_stdlib>\n\
                using namespace metal;\n\
                struct GemmDims { uint m; uint n; uint k; };\n\
                kernel void gemm(device const float* a [[buffer(0)]],\n\
                                device const float* b [[buffer(1)]],\n\
                                device float* c [[buffer(2)]],\n\
                                constant GemmDims& dims [[buffer(3)]],\n\
                                uint2 gid [[thread_position_in_grid]]) {\n\
                    if (gid.x >= dims.n || gid.y >= dims.m) { return; }\n\
                    float acc = 0.0f;\n\
                    for (uint i = 0; i < dims.k; ++i) { acc = fma(a[gid.y * dims.k + i], b[i * dims.n + gid.x], acc); }\n\
                    c[gid.y * dims.n + gid.x] = acc;\n\
                }\n";

            const RELU_KERNEL: &str = "#include <metal_stdlib>\n\
                using namespace metal;\n\
                kernel void relu(device const float* x [[buffer(0)]],\n\
                                device float* y [[buffer(1)]],\n\
                                constant uint& n [[buffer(2)]],\n\
                                uint i [[thread_position_in_grid]]) {\n\
                    if (i >= n) { return; }\n\
                    y[i] = max(x[i], 0.0f);\n\
                }\n";

            const TOPK_KERNEL: &str = "#include <metal_stdlib>\n\
                using namespace metal;\n\
                struct TopkParams { uint n; uint k; };\n\
                kernel void topk(device const float* scores [[buffer(0)]],\n\
                                device uint* out_index [[buffer(1)]],\n\
                                device float* out_value [[buffer(2)]],\n\
                                constant TopkParams& params [[buffer(3)]],\n\
                                uint gid [[thread_position_in_grid]]) {\n\
                    if (gid != 0) { return; }\n\
                    for (uint j = 0; j < params.k; ++j) { out_value[j] = -INFINITY; out_index[j] = 0; }\n\
                    for (uint i = 0; i < params.n; ++i) {\n\
                        float v = scores[i];\n\
                        uint at = i;\n\
                        for (uint j = 0; j < params.k; ++j) {\n\
                            if (v > out_value[j]) {\n\
                                float tv = out_value[j]; uint ti = out_index[j];\n\
                                out_value[j] = v; out_index[j] = at;\n\
                                v = tv; at = ti;\n\
                            }\n\
                        }\n\
                    }\n\
                }\n";

            const DTYPE_TABLE_KERNEL: &str = "#include <metal_stdlib>\n\
                using namespace metal;\n\
                kernel void dtypes(device const half* h [[buffer(1)]],\n\
                                device const float* f [[buffer(0)]],\n\
                                device const int* i [[buffer(3)]],\n\
                                device const uint* u [[buffer(2)]],\n\
                                device const bool* b [[buffer(4)]],\n\
                                device float* out [[buffer(5)]]) {\n\
                    out[0] = f[0] + float(h[0]) + float(u[0]) + float(i[0]) + (b[0] ? 1.0f : 0.0f);\n\
                }\n";

            fn msl<'a>(source: &'a str, entry_point: &'a str) -> PipelineInput<'a> {
                PipelineInput::Msl {
                    source,
                    entry_point,
                }
            }

            fn msl_safe<'a>(source: &'a str, entry_point: &'a str) -> PipelineInput<'a> {
                PipelineInput::MslWithOptions {
                    source,
                    entry_point,
                    math_mode: MslMathMode::Safe,
                }
            }

            fn reflect(
                device: &MetalDevice,
                input: &PipelineInput<'_>,
                layout: &BindingLayout,
            ) -> PipelineReflection {
                let function = device.compile_function(input, layout).expect("compile");
                let (_state, reflection) = device.reflect_function(&function).expect("reflect");
                reflection
            }

            fn buffer(slot: u32, bytes: u64, data_type: ReflectedDataType) -> ReflectedBuffer {
                ReflectedBuffer {
                    slot,
                    size: ReflectedSize::Bytes(bytes),
                    data_type,
                }
            }

            /// GEMM のカーネルの引数 4 つが slot・バイト長・型どおりに読める（ART-89 のポインタ）。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn reflect_function_reads_the_gemm_kernel_arguments() {
                let device = new_device();
                let layout = BindingLayout::new(vec![0, 1, 2, 3]);
                let got = reflect(&device, &msl(GEMM_KERNEL, "gemm"), &layout);
                assert_eq!(
                    got,
                    PipelineReflection {
                        argument_count: 4,
                        buffers: vec![
                            buffer(0, 4, ReflectedDataType::Float),
                            buffer(1, 4, ReflectedDataType::Float),
                            buffer(2, 4, ReflectedDataType::Float),
                            buffer(3, 12, ReflectedDataType::Struct),
                        ],
                    }
                );
            }

            /// 要素ごと演算 Relu のカーネルの引数 3 つが slot・バイト長・型どおりに読める（ART-89 のポインタ）。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn reflect_function_reads_the_relu_kernel_arguments() {
                let device = new_device();
                let layout = BindingLayout::new(vec![0, 1, 2]);
                let got = reflect(&device, &msl(RELU_KERNEL, "relu"), &layout);
                assert_eq!(
                    got,
                    PipelineReflection {
                        argument_count: 3,
                        buffers: vec![
                            buffer(0, 4, ReflectedDataType::Float),
                            buffer(1, 4, ReflectedDataType::Float),
                            buffer(2, 4, ReflectedDataType::UInt),
                        ],
                    }
                );
            }

            /// 部分 Top-k のカーネルの引数 4 つが slot・バイト長・型どおりに読める（ART-89 のポインタ）。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn reflect_function_reads_the_topk_kernel_arguments() {
                let device = new_device();
                let layout = BindingLayout::new(vec![0, 1, 2, 3]);
                let got = reflect(&device, &msl(TOPK_KERNEL, "topk"), &layout);
                assert_eq!(
                    got,
                    PipelineReflection {
                        argument_count: 4,
                        buffers: vec![
                            buffer(0, 4, ReflectedDataType::Float),
                            buffer(1, 4, ReflectedDataType::UInt),
                            buffer(2, 4, ReflectedDataType::Float),
                            buffer(3, 8, ReflectedDataType::Struct),
                        ],
                    }
                );
            }

            /// `Msl` と `Safe` 指定の `MslWithOptions` で読める引数が同じで、どちらもパイプラインになる（ART-89 のポインタ）。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn msl_and_safe_options_reflect_the_same_arguments_and_create_pipeline() {
                let device = new_device();
                let cases: [(&str, &str, Vec<u32>); 3] = [
                    (GEMM_KERNEL, "gemm", vec![0, 1, 2, 3]),
                    (RELU_KERNEL, "relu", vec![0, 1, 2]),
                    (TOPK_KERNEL, "topk", vec![0, 1, 2, 3]),
                ];
                for (source, entry, slots) in cases {
                    let layout = BindingLayout::new(slots);
                    let plain = reflect(&device, &msl(source, entry), &layout);
                    let safe = reflect(&device, &msl_safe(source, entry), &layout);
                    assert_eq!(plain, safe, "entry={entry}");
                    assert!(
                        device.create_pipeline(msl(source, entry), &layout).is_ok(),
                        "entry={entry}"
                    );
                    assert!(
                        device
                            .create_pipeline(msl_safe(source, entry), &layout)
                            .is_ok(),
                        "entry={entry}"
                    );
                }
            }

            /// 5 つの型のバッファが slot の昇順に並び、型とバイト長が対応表どおりになる（ART-89 のポインタ）。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn reflect_function_maps_five_dtypes_by_slot_order() {
                let device = new_device();
                let layout = BindingLayout::new(vec![0, 1, 2, 3, 4, 5]);
                let got = reflect(&device, &msl(DTYPE_TABLE_KERNEL, "dtypes"), &layout);
                assert_eq!(got.argument_count, 6);
                assert_eq!(got.buffers.len(), 6);
                let slots: Vec<u32> = got.buffers.iter().map(|b| b.slot).collect();
                assert_eq!(slots, vec![0, 1, 2, 3, 4, 5]);
                let dtypes = [DType::F32, DType::F16, DType::U32, DType::I32, DType::Bool];
                for (b, d) in got.buffers.iter().zip(dtypes) {
                    assert_eq!(Some(b.data_type), expected_data_type(d), "slot={}", b.slot);
                    assert_eq!(
                        b.size,
                        ReflectedSize::Bytes(d.byte_size()),
                        "slot={}",
                        b.slot
                    );
                }
                assert_eq!(got.buffers[5], buffer(5, 4, ReflectedDataType::Float));
            }
        }

        /// 成果物の検査の口が device から届き、metallib の経路が入力の誤りを表に触れずに拒むことの確認。
        #[cfg(feature = "artifact-inspection")]
        mod artifact_hooks_reach {
            use super::*;
            use fandhe_silicon_core::execution::DType;
            use std::path::Path;

            fn spec(slot: u32) -> OperandSpec<'static> {
                OperandSpec {
                    slot,
                    dtype: DType::F32,
                    shape: &[4],
                    stride: &[1],
                    alignment: 4,
                }
            }

            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn metallib_route_rejects_bad_inputs_without_touching_the_table() {
                let device = new_device();
                let hooks = device.artifact_hooks().expect("artifact hooks");
                let before = device.lock_pipelines().map.len();
                let absolute = std::env::temp_dir().join("fandhe-silicon-unused.metallib");

                let duplicated = [spec(0), spec(0)];
                assert!(matches!(
                    hooks.create_pipeline_checked_from_metallib(&absolute, "k", &duplicated),
                    Err(ContractError::InvalidArgument(_))
                ));
                assert_eq!(device.lock_pipelines().map.len(), before);

                let declared = [spec(0)];
                assert!(matches!(
                    hooks.create_pipeline_checked_from_metallib(
                        Path::new("relative.metallib"),
                        "k",
                        &declared
                    ),
                    Err(ContractError::InvalidArgument(_))
                ));
                assert_eq!(device.lock_pipelines().map.len(), before);

                let missing = std::env::temp_dir().join(format!(
                    "fandhe-silicon-missing-{}.metallib",
                    std::process::id()
                ));
                assert!(matches!(
                    hooks.create_pipeline_checked_from_metallib(&missing, "k", &declared),
                    Err(ContractError::ArtifactRejected {
                        kind: "metallib",
                        ..
                    })
                ));
                assert_eq!(device.lock_pipelines().map.len(), before);
            }
        }

        /// 一覧が空の状態の確保は、全バイトが 0（MEM-2 のポインタ）。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_fresh_allocation_reads_back_all_zero() {
            let device = new_device();
            for len in [1_u64, 4096, 4097, 65_536] {
                let h = device
                    .allocate(
                        len,
                        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
                    )
                    .expect("allocate");
                let bytes = device
                    .read_range("download_blocking", &h, 0, len)
                    .expect("read");
                assert_eq!(bytes.len() as u64, len);
                assert_eq!(bytes.iter().filter(|b| **b != 0).count(), 0, "len={len}");
            }
            assert_eq!(device.test_pool_reuse_count(), 0);
        }

        /// upload -> free -> allocate を 1,000 回くり返しても、再利用されたバッファから以前の内容が読めない
        /// （MEM-17 のポインタ）。再利用が実際に起きたこと（回数と slot の一致の回数）も確かめる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn reused_buffers_never_expose_previous_contents_over_1000_rounds() {
            const LEN: u64 = 4097;
            let device = new_device();
            let mut handle = device
                .allocate(
                    LEN,
                    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
                )
                .expect("allocate");
            let mut seen_slot = device.test_slot_of(&handle).expect("slot");
            for round in 0..1000_u32 {
                let fill = u8::try_from(round % 255).unwrap_or(0) + 1;
                device
                    .upload(&handle, 0, &vec![fill; LEN as usize])
                    .expect("upload");
                device.free(handle);
                handle = device
                    .allocate(
                        LEN,
                        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
                    )
                    .expect("allocate");
                let bytes = device
                    .read_range("download_blocking", &handle, 0, LEN)
                    .expect("read");
                let nonzero = bytes.iter().filter(|b| **b != 0).count();
                assert_eq!(nonzero, 0, "round={round}");
                let slot = device.test_slot_of(&handle).expect("slot");
                assert_eq!(slot, seen_slot, "round={round}: the slot was not reused");
                seen_slot = slot;
            }
            let reused = device.test_pool_reuse_count();
            let matched = device.test_pool_slot_match_count();
            println!("pool_reuse_count={reused} pool_slot_match_count={matched}");
            assert!(reused >= 1, "no reuse happened");
            assert_eq!(reused, 1000);
            assert_eq!(matched, reused);
        }

        /// 解放したハンドルは、同じ大きさの再利用の後も新しいハンドルに当たらない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_freed_handle_does_not_alias_the_reused_buffer() {
            let device = new_device();
            let first = device
                .allocate(
                    64,
                    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
                )
                .expect("allocate");
            let stale = BufferHandle::__backend_new(
                first.__backend_generation(),
                first.__backend_id(),
                first.__backend_device_id(),
                64,
                BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            );
            let first_slot = device.test_slot_of(&first).expect("slot");
            device.free(first);
            assert_eq!(device.test_pending_release_count(), 0);
            let second = device
                .allocate(
                    64,
                    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
                )
                .expect("allocate");
            assert_ne!(stale.__backend_id(), second.__backend_id());
            assert_eq!(device.test_pool_reuse_count(), 1);
            assert_eq!(device.test_slot_of(&second), Some(first_slot));
            let r = device.upload(&stale, 0, &[1]);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            // 解放済みのハンドルでの二重の free は、一覧に何も足さない。
            device.free(stale);
            assert_eq!(device.test_pool_len(), 0);
        }

        /// 一覧が上限を超えて溜まらない。別の大きさは再利用されない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn the_pool_is_bounded_and_matches_only_the_same_length() {
            let device = new_device();
            let handles: Vec<_> = (0..POOL_MAX_ENTRIES + 4)
                .map(|_| device.allocate(32, BufferUsage::empty()).expect("allocate"))
                .collect();
            for h in handles {
                device.free(h);
            }
            assert_eq!(device.test_pool_len(), POOL_MAX_ENTRIES);
            let other = device.allocate(33, BufferUsage::empty()).expect("allocate");
            assert_eq!(device.test_pool_reuse_count(), 0);
            assert_eq!(device.test_pool_len(), POOL_MAX_ENTRIES);
            device.free(other);
        }

        /// CMD-1 のポインタ。記録先を作る・破棄するだけでは投入の件数が増えず、破棄で開いている件数が戻る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn creating_and_dropping_encoders_does_not_submit() {
            let device = new_device();
            let a = device.create_encoder();
            let b = device.create_encoder();
            assert_eq!(device.test_open_encoder_count(), 2);
            assert_eq!(device.test_submitted_count(), 0);
            drop(a);
            assert_eq!(device.test_open_encoder_count(), 1);
            drop(b);
            assert_eq!(device.test_open_encoder_count(), 0);
            assert_eq!(device.test_submitted_count(), 0);
        }

        /// CMD-12 のポインタ。別 device の記録先は投入されず、元の device の件数も変わらない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn foreign_encoder_is_rejected_without_submitting() {
            let first = new_device();
            let second = new_device();
            let foreign = first.create_encoder();
            let r = second.submit(foreign, &[]);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            assert_eq!(second.test_submitted_count(), 0);
            assert_eq!(first.test_submitted_count(), 0);
            // 記録先は破棄で元の device の表から外れる。
            assert_eq!(first.test_open_encoder_count(), 0);
        }

        /// 試験専用。確定を遅らせている間、溜めたコマンドバッファを持つ。落とすと必ず確定する。
        ///
        /// assert が落ちて巻き戻っても、確定していないコマンドバッファは `Drop` の完了待ちで永久に待つので、
        /// device より先に解放する。device の後に宣言し（先に落ちる）、device を落とす試験では明示で解放してから落とす。
        struct HeldCommits<'a>(&'a MetalDevice);

        impl<'a> HeldCommits<'a> {
            fn new(device: &'a MetalDevice) -> Self {
                device.hold_commits();
                Self(device)
            }

            fn release(&self) {
                self.0.release_held_commits();
            }

            /// 確定し、溜めていたコマンドバッファがすべて終わるまで待つ。submission の表は駆動しない
            /// （コマンドバッファ自身の完了待ちなので、callback は呼ばれない）。
            fn release_and_wait_all(&self) {
                for buffer in self.0.release_held_commits() {
                    buffer.waitUntilCompleted();
                }
            }
        }

        impl Drop for HeldCommits<'_> {
            fn drop(&mut self) {
                self.0.release_held_commits();
            }
        }

        type Seen = Arc<Mutex<Vec<CompletionState>>>;

        /// 登録の時点では未完了（確定していない）なので、callback は登録の中で呼ばれない。それを固定して記録先を返す。
        fn register_pending(device: &MetalDevice, token: SubmitToken) -> Seen {
            let seen: Seen = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&seen);
            device.on_complete(
                token,
                Box::new(move |state| sink.lock().expect("lock").push(state)),
            );
            let at_registration = !seen.lock().expect("lock").is_empty();
            println!("called_at_registration={at_registration}");
            assert!(!at_registration, "callback was called at registration");
            seen
        }

        /// 確定前は駆動しても呼ばれず、確定後に `drive` を 10 秒まで繰り返すと `Complete` で 1 回だけ呼ばれる。
        fn assert_driven_once(held: &HeldCommits<'_>, seen: &Seen, mut drive: impl FnMut()) {
            drive();
            assert!(
                seen.lock().expect("lock").is_empty(),
                "called while pending"
            );
            held.release();
            let started = std::time::Instant::now();
            while seen.lock().expect("lock").is_empty() {
                assert!(
                    started.elapsed() < std::time::Duration::from_secs(10),
                    "callback was not called"
                );
                drive();
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            drive();
            assert_eq!(*seen.lock().expect("lock"), vec![CompletionState::Complete]);
        }

        fn submit_empty(device: &MetalDevice) -> SubmitToken {
            device.submit(device.create_encoder(), &[]).expect("submit")
        }

        // CMD-85
        /// 通常の操作では、登録した検証の報告の関数は呼ばれない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn the_validation_callback_is_not_called_by_normal_operations() {
            let device = new_device();
            let mut counts: Vec<Arc<AtomicU64>> = Vec::new();
            for _ in 0..2 {
                let count = Arc::new(AtomicU64::new(0));
                counts.push(Arc::clone(&count));
                let c = Arc::clone(&count);
                let callback: ValidationCallback = Box::new(move |_| {
                    c.fetch_add(1, Ordering::SeqCst);
                });
                ValidationIntake::set_validation_callback(&device, callback);
                let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
                let h = device.allocate(16, usage).expect("allocate");
                device.upload(&h, 0, &[0u8; 16]).expect("upload");
                let token = submit_empty(&device);
                let started = std::time::Instant::now();
                while device.poll(token) != CompletionState::Complete {
                    assert!(
                        started.elapsed() < std::time::Duration::from_secs(30),
                        "submission did not complete"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                device.on_complete(token, Box::new(move |_state| {}));
                device.free(h);
                for c in &counts {
                    assert_eq!(c.load(Ordering::SeqCst), 0);
                }
                assert_eq!(device.validation.delivered_count(), 0);
                assert_eq!(device.validation.undelivered_count(), 0);
            }
        }

        /// TASK-595。`submit` の中で駆動される経路を決定的に通す。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn drive_path_submit_calls_a_pending_registration() {
            let device = new_device();
            let held = HeldCommits::new(&device);
            let token = submit_empty(&device);
            let seen = register_pending(&device, token);
            assert_driven_once(&held, &seen, || {
                submit_empty(&device);
            });
        }

        /// TASK-595。`submit_many` の中で駆動される経路を決定的に通す。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn drive_path_submit_many_calls_a_pending_registration() {
            let device = new_device();
            let held = HeldCommits::new(&device);
            let token = submit_empty(&device);
            let seen = register_pending(&device, token);
            assert_driven_once(&held, &seen, || {
                device
                    .submit_many(vec![device.create_encoder()], &[], &[])
                    .expect("submit_many");
            });
        }

        /// TASK-595。`allocate` の中で駆動される経路を決定的に通す。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn drive_path_allocate_calls_a_pending_registration() {
            let device = new_device();
            let held = HeldCommits::new(&device);
            let token = submit_empty(&device);
            let seen = register_pending(&device, token);
            assert_driven_once(&held, &seen, || {
                let h = device.allocate(16, BufferUsage::empty()).expect("allocate");
                device.free(h);
            });
        }

        /// TASK-595。`poll` の中で駆動される経路を決定的に通す。未確定の間の `poll` は `Pending`。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn drive_path_poll_calls_a_pending_registration() {
            let device = new_device();
            let held = HeldCommits::new(&device);
            let token = submit_empty(&device);
            assert_eq!(device.poll(token), CompletionState::Pending);
            let seen = register_pending(&device, token);
            assert_driven_once(&held, &seen, || {
                device.poll(token);
            });
        }

        /// TASK-595。`poll_ex` の中で駆動される経路を決定的に通す。未確定の間の `poll_ex` は `Pending`。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn drive_path_poll_ex_calls_a_pending_registration() {
            let device = new_device();
            let held = HeldCommits::new(&device);
            let token = submit_empty(&device);
            assert_eq!(device.poll_ex(token), CompletionStateEx::Pending);
            let seen = register_pending(&device, token);
            assert_driven_once(&held, &seen, || {
                device.poll_ex(token);
            });
        }

        /// TASK-595。`wait_blocking(None)` の中で駆動される経路だけを決定的に通す。
        ///
        /// 未確定のコマンドバッファの完了は待てないので、確定してから待つ。確定までは呼ばれていないことを固定する。
        #[cfg(feature = "native-blocking-wait")]
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn drive_path_wait_blocking_calls_a_pending_registration() {
            let device = new_device();
            let held = HeldCommits::new(&device);
            let token = submit_empty(&device);
            let seen = register_pending(&device, token);
            assert!(seen.lock().expect("lock").is_empty());
            held.release();
            device.wait_blocking(token, None).expect("wait_blocking");
            assert_eq!(*seen.lock().expect("lock"), vec![CompletionState::Complete]);
        }

        /// TASK-595。panic が駆動の呼び出し（この試験では `poll`）から 1 回だけ伝わり、残りの callback は 1 回呼ばれ、
        /// device は使い続けられる。この試験は `poll` からの伝わりだけを確かめる。
        ///
        /// 確定を保留して 2 つを登録し、確定して両方の完了を待ってから 1 回だけ駆動する。panic する callback と
        /// その後ろの callback は、毎回同じ駆動に入る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn drive_path_panic_propagates_from_drive_once_and_the_rest_are_called() {
            let device = new_device();
            let held = HeldCommits::new(&device);
            let first = submit_empty(&device);
            let second = submit_empty(&device);
            let at_registration = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                device.on_complete(first, Box::new(|_| panic!("callback failed")));
            }))
            .is_err();
            assert!(!at_registration, "the panic came from registration");
            let seen = register_pending(&device, second);
            // 両方のコマンドバッファが終わってから 1 回だけ駆動し、panic する callback と
            // その後ろの callback が同じ駆動に入る経路を必ず通す。
            held.release_and_wait_all();
            let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                device.poll(second);
            }))
            .is_err();
            assert!(
                panicked,
                "the drive did not propagate the panic (the commits were not held, or the callback was not called)"
            );
            assert_eq!(
                *seen.lock().expect("lock"),
                vec![CompletionState::Complete],
                "the callback after the panicking one was not called in the same drive"
            );
            println!("panic_propagated_from=drive");
            // 以後の駆動では panic せず、残りの callback も 1 回のまま。device は使い続けられる。
            for _ in 0..3 {
                assert_eq!(device.poll(second), CompletionState::Complete);
            }
            assert_eq!(*seen.lock().expect("lock"), vec![CompletionState::Complete]);
            assert_eq!(device.poll(first), CompletionState::Complete);
            submit_empty(&device);
        }

        /// TASK-595。未確定の登録が残ったまま device を落とすと、`Drop` の中で残りの callback が 1 回呼ばれる。
        ///
        /// 未確定のまま落とすと `Drop` の完了待ちが戻らないので、確定してから落とす。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn drive_path_dropping_the_device_calls_a_pending_registration_once() {
            let device = new_device();
            let held = HeldCommits::new(&device);
            let token = submit_empty(&device);
            let seen = register_pending(&device, token);
            assert!(seen.lock().expect("lock").is_empty());
            held.release();
            drop(held);
            drop(device);
            assert_eq!(*seen.lock().expect("lock"), vec![CompletionState::Complete]);
        }

        /// CMD-11 のポインタ。空でない `wait` は投入せず `Unsupported` で、記録先は破棄で閉じる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn non_empty_wait_is_unsupported_without_submitting() {
            let device = new_device();
            let encoder = device.create_encoder();
            let r = device.submit(encoder, &[ImportedSemaphoreHandle::__backend_new(1)]);
            assert!(matches!(r, Err(ContractError::Unsupported { .. })), "{r:?}");
            assert_eq!(device.test_submitted_count(), 0);
            assert_eq!(device.test_open_encoder_count(), 0);
        }

        const KERNEL: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            kernel void k(device float* out [[buffer(0)]], uint tid [[thread_position_in_grid]]) {\n\
                out[tid] = 1.0;\n\
            }\n";

        const SPECIALIZED_KERNEL: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            constant uint N [[function_constant(0)]];\n\
            constant bool B [[function_constant(1)]];\n\
            kernel void k(device uint* out [[buffer(0)]]) {\n\
                out[0] = N;\n\
                if (B) { out[1] = 1; }\n\
            }\n";

        fn msl(entry_point: &str) -> PipelineInput<'_> {
            PipelineInput::Msl {
                source: KERNEL,
                entry_point,
            }
        }

        /// TASK-773 のポインタ。MSL から `Ok(PipelineHandle)` が返り、device の識別子が入る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn create_pipeline_returns_a_handle_of_this_device() {
            let device = new_device();
            let h = device
                .create_pipeline(msl("k"), &BindingLayout::new(vec![0]))
                .expect("create_pipeline");
            assert_eq!(h.__backend_device_id(), device.id);
        }

        /// 要求つきの生成は、宣言をまとめた列を handle に持たせ、表に 1 件足す。`create_pipeline` の handle は空の列を持つ。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn create_pipeline_with_requirements_keeps_the_merged_requirements() {
            use crate::backend_metal::METAL_FEATURE_TABLE;
            use fandhe_silicon_core::capability_requirement::{merge_requirements, satisfies};

            let device = new_device();
            let layout = BindingLayout::new(vec![0]);
            let feature = METAL_FEATURE_TABLE
                .iter()
                .map(|row| row.feature)
                .find(|f| satisfies(device.query(*f), CapabilityLevel::S1))
                .expect("a feature the device satisfies at S1");
            let declared = [
                Requirement {
                    feature,
                    required: CapabilityLevel::S1,
                },
                Requirement {
                    feature,
                    required: CapabilityLevel::S1,
                },
            ];
            let before = device.lock_pipelines().map.len();
            let handle = device
                .create_pipeline_with_requirements(msl("k"), &layout, &declared)
                .expect("create_pipeline_with_requirements");
            assert_eq!(
                handle.__backend_requirements(),
                merge_requirements(&[], &declared)
                    .expect("merge")
                    .as_slice()
            );
            assert_eq!(handle.__backend_device_id(), device.id);
            assert_eq!(device.lock_pipelines().map.len(), before + 1);
            let plain = device
                .create_pipeline(msl("k"), &layout)
                .expect("create_pipeline");
            assert!(plain.__backend_requirements().is_empty());
        }

        /// 2 回作ると識別子が違う。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn create_pipeline_twice_gives_different_ids() {
            let device = new_device();
            let layout = BindingLayout::new(vec![0]);
            let a = device.create_pipeline(msl("k"), &layout).expect("a");
            let b = device.create_pipeline(msl("k"), &layout).expect("b");
            assert_ne!(a.__backend_id(), b.__backend_id());
            assert_eq!(device.lock_pipelines().map.len(), 2);
        }

        /// `[[function_constant(N)]]` を持つ MSL は、`U32` と `Bool` を与えて `Ok` になる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn specialized_msl_with_u32_and_bool_constants_is_created() {
            let device = new_device();
            let constants = [
                FunctionConstant {
                    index: 0,
                    value: FunctionConstantValue::U32(u32::MAX),
                },
                FunctionConstant {
                    index: 1,
                    value: FunctionConstantValue::Bool(true),
                },
            ];
            let r = device.create_pipeline(
                PipelineInput::MslSpecialized {
                    source: SPECIALIZED_KERNEL,
                    entry_point: "k",
                    function_constants: &constants,
                },
                &BindingLayout::new(vec![0]),
            );
            assert!(r.is_ok(), "{r:?}");
        }

        /// `is_function_constant_defined` で未設定を扱う function constant を持つ MSL は、
        /// 定数が空の `MslSpecialized` でも `Ok` になる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn empty_msl_specialized_with_optional_function_constant_is_created() {
            const OPTIONAL_KERNEL: &str = "#include <metal_stdlib>\n\
                using namespace metal;\n\
                constant uint k [[function_constant(0)]];\n\
                constant bool has_k = is_function_constant_defined(k);\n\
                kernel void opt(device uint* out [[buffer(0)]]) {\n\
                    out[0] = has_k ? k : 0;\n\
                }\n";
            let device = new_device();
            let r = device.create_pipeline(
                PipelineInput::MslSpecialized {
                    source: OPTIONAL_KERNEL,
                    entry_point: "opt",
                    function_constants: &[],
                },
                &BindingLayout::new(vec![0]),
            );
            assert!(r.is_ok(), "{r:?}");
        }

        /// 文法の誤った MSL は `ArtifactRejected { kind: "msl" }`。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn invalid_msl_is_artifact_rejected() {
            let device = new_device();
            let r = device.create_pipeline(
                PipelineInput::Msl {
                    source: "kernel void k( {",
                    entry_point: "k",
                },
                &BindingLayout::new(vec![]),
            );
            assert!(
                matches!(r, Err(ContractError::ArtifactRejected { kind: "msl", .. })),
                "{r:?}"
            );
        }

        /// 存在しない入口名は `ArtifactRejected { kind: "msl" }`。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn missing_entry_point_is_artifact_rejected() {
            let device = new_device();
            let r = device.create_pipeline(msl("no_such_entry"), &BindingLayout::new(vec![]));
            assert!(
                matches!(r, Err(ContractError::ArtifactRejected { kind: "msl", .. })),
                "{r:?}"
            );
        }

        /// `function_constant(0)` を `uint` で宣言したソースに、`Bool` を渡すと型違いで拒まれる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn constant_of_the_wrong_type_is_artifact_rejected() {
            let device = new_device();
            let constants = [FunctionConstant {
                index: 0,
                value: FunctionConstantValue::Bool(true),
            }];
            let r = device.create_pipeline(
                PipelineInput::MslSpecialized {
                    source: "#include <metal_stdlib>\n\
                        using namespace metal;\n\
                        constant uint N [[function_constant(0)]];\n\
                        kernel void k(device uint* out [[buffer(0)]]) { out[0] = N; }\n",
                    entry_point: "k",
                    function_constants: &constants,
                },
                &BindingLayout::new(vec![0]),
            );
            assert!(
                matches!(r, Err(ContractError::ArtifactRejected { kind: "msl", .. })),
                "{r:?}"
            );
        }

        /// `function_constant` を宣言したソースに、空の定数の `MslSpecialized` を渡すと拒まれる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn specialized_msl_with_no_constants_is_artifact_rejected() {
            let device = new_device();
            let r = device.create_pipeline(
                PipelineInput::MslSpecialized {
                    source: SPECIALIZED_KERNEL,
                    entry_point: "k",
                    function_constants: &[],
                },
                &BindingLayout::new(vec![0]),
            );
            assert!(
                matches!(r, Err(ContractError::ArtifactRejected { .. })),
                "{r:?}"
            );
        }

        /// 必須の定数の一部だけを渡した `MslSpecialized` は、特殊化の前に拒まれる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn specialized_msl_missing_a_required_constant_is_artifact_rejected() {
            const TWO_REQUIRED: &str = "#include <metal_stdlib>\n\
                using namespace metal;\n\
                constant uint A [[function_constant(0)]];\n\
                constant uint B [[function_constant(1)]];\n\
                kernel void k(device uint* out [[buffer(0)]]) { out[0] = A + B; }\n";
            let device = new_device();
            let constants = [FunctionConstant {
                index: 0,
                value: FunctionConstantValue::U32(1),
            }];
            let r = device.create_pipeline(
                PipelineInput::MslSpecialized {
                    source: TWO_REQUIRED,
                    entry_point: "k",
                    function_constants: &constants,
                },
                &BindingLayout::new(vec![0]),
            );
            match r {
                Err(ContractError::ArtifactRejected {
                    kind: "msl",
                    reason,
                }) => assert_eq!(
                    reason,
                    "required function constant at index 1 was not provided"
                ),
                other => panic!("{other:?}"),
            }
        }

        /// 必須の定数を持つカーネルは、`Msl`（定数の並びが空）でも拒まれる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn msl_with_a_required_constant_is_artifact_rejected() {
            let device = new_device();
            let r = device.create_pipeline(
                PipelineInput::Msl {
                    source: SPECIALIZED_KERNEL,
                    entry_point: "k",
                },
                &BindingLayout::new(vec![0]),
            );
            assert!(
                matches!(r, Err(ContractError::ArtifactRejected { kind: "msl", .. })),
                "{r:?}"
            );
        }

        /// 8×8×8 の f32 の GEMM（1 スレッドが出力の 1 要素を k の昇順の `fma` で求める）。
        const GEMM_8X8X8: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            kernel void gemm8(device const float* a [[buffer(0)]],\n\
                            device const float* b [[buffer(1)]],\n\
                            device float* c [[buffer(2)]],\n\
                            uint2 gid [[thread_position_in_grid]]) {\n\
                if (gid.x >= 8 || gid.y >= 8) { return; }\n\
                float acc = 0.0f;\n\
                for (uint k = 0; k < 8; ++k) { acc = fma(a[gid.y * 8 + k], b[k * 8 + gid.x], acc); }\n\
                c[gid.y * 8 + gid.x] = acc;\n\
            }\n";

        fn msl_with_options(source: &str, mode: MslMathMode) -> PipelineInput<'_> {
            PipelineInput::MslWithOptions {
                source,
                entry_point: "gemm8",
                math_mode: mode,
            }
        }

        /// TASK-774 のポインタ（COMP-99）。同じ GEMM のソースが `Safe` と `Fast` の `MslWithOptions` で
        /// それぞれ `Ok(PipelineHandle)` になり、別の識別子で表に入る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn msl_with_options_safe_and_fast_are_created() {
            let device = new_device();
            let layout = BindingLayout::new(vec![0, 1, 2]);
            let safe = device
                .create_pipeline(msl_with_options(GEMM_8X8X8, MslMathMode::Safe), &layout)
                .expect("safe");
            let fast = device
                .create_pipeline(msl_with_options(GEMM_8X8X8, MslMathMode::Fast), &layout)
                .expect("fast");
            assert_eq!(safe.__backend_device_id(), device.id);
            assert_eq!(fast.__backend_device_id(), device.id);
            assert_ne!(safe.__backend_id(), fast.__backend_id());
            assert_eq!(device.lock_pipelines().map.len(), 2);
        }

        /// TASK-774 のポインタ（COMP-20）。function constant・数学モード・関数の精度を同時に指定した
        /// `MslSpecializedWithOptions` が、数学モード 2 値 × 関数の精度 2 値のすべてで `Ok` になる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn msl_specialized_with_options_is_created_for_every_mode_and_function_choice() {
            let device = new_device();
            let constants = [
                FunctionConstant {
                    index: 0,
                    value: FunctionConstantValue::U32(7),
                },
                FunctionConstant {
                    index: 1,
                    value: FunctionConstantValue::Bool(false),
                },
            ];
            for mode in [MslMathMode::Safe, MslMathMode::Fast] {
                for functions in [MslFloatFunctions::Fast, MslFloatFunctions::Precise] {
                    let r = device.create_pipeline(
                        PipelineInput::MslSpecializedWithOptions {
                            source: SPECIALIZED_KERNEL,
                            entry_point: "k",
                            function_constants: &constants,
                            math_mode: mode,
                            float_functions: functions,
                        },
                        &BindingLayout::new(vec![0]),
                    );
                    assert!(r.is_ok(), "{mode:?} {functions:?}: {r:?}");
                }
            }
            assert_eq!(device.lock_pipelines().map.len(), 4);
        }

        /// オプション付きの入力でも、文法の誤りと存在しない入口名は `ArtifactRejected { kind: "msl" }`。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn invalid_msl_with_options_is_artifact_rejected() {
            let device = new_device();
            for mode in [MslMathMode::Safe, MslMathMode::Fast] {
                let r = device.create_pipeline(
                    msl_with_options("kernel void gemm8( {", mode),
                    &BindingLayout::new(vec![]),
                );
                assert!(
                    matches!(r, Err(ContractError::ArtifactRejected { kind: "msl", .. })),
                    "{r:?}"
                );
                let r = device.create_pipeline(
                    PipelineInput::MslWithOptions {
                        source: GEMM_8X8X8,
                        entry_point: "no_such_entry",
                        math_mode: mode,
                    },
                    &BindingLayout::new(vec![]),
                );
                assert!(
                    matches!(r, Err(ContractError::ArtifactRejected { kind: "msl", .. })),
                    "{r:?}"
                );
            }
            assert!(device.lock_pipelines().map.is_empty());
        }

        /// 必須の定数を持つカーネルは、定数が空の `MslSpecializedWithOptions` でも `MslWithOptions` でも拒まれる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn option_inputs_without_a_required_constant_are_artifact_rejected() {
            let device = new_device();
            let specialized = device.create_pipeline(
                PipelineInput::MslSpecializedWithOptions {
                    source: SPECIALIZED_KERNEL,
                    entry_point: "k",
                    function_constants: &[],
                    math_mode: MslMathMode::Safe,
                    float_functions: MslFloatFunctions::Precise,
                },
                &BindingLayout::new(vec![0]),
            );
            assert!(
                matches!(
                    specialized,
                    Err(ContractError::ArtifactRejected { kind: "msl", .. })
                ),
                "{specialized:?}"
            );
            let plain = device.create_pipeline(
                PipelineInput::MslWithOptions {
                    source: SPECIALIZED_KERNEL,
                    entry_point: "k",
                    math_mode: MslMathMode::Safe,
                },
                &BindingLayout::new(vec![0]),
            );
            assert!(
                matches!(
                    plain,
                    Err(ContractError::ArtifactRejected { kind: "msl", .. })
                ),
                "{plain:?}"
            );
        }

        /// オプション付きの入力でも、重複した slot・重複した定数・範囲外の定数の番号は、Metal を呼ぶ前に
        /// `InvalidArgument` で拒まれ、表に何も入らない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn option_inputs_reject_duplicate_slots_and_bad_constants_before_compiling() {
            let device = new_device();
            let r = device.create_pipeline(
                msl_with_options(GEMM_8X8X8, MslMathMode::Safe),
                &BindingLayout::new(vec![0, 1, 0]),
            );
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            let bad = [
                [
                    FunctionConstant {
                        index: 0,
                        value: FunctionConstantValue::U32(1),
                    },
                    FunctionConstant {
                        index: 0,
                        value: FunctionConstantValue::U32(2),
                    },
                ],
                [
                    FunctionConstant {
                        index: 65536,
                        value: FunctionConstantValue::U32(1),
                    },
                    FunctionConstant {
                        index: 1,
                        value: FunctionConstantValue::Bool(true),
                    },
                ],
            ];
            for constants in &bad {
                let r = device.create_pipeline(
                    PipelineInput::MslSpecializedWithOptions {
                        source: SPECIALIZED_KERNEL,
                        entry_point: "k",
                        function_constants: constants,
                        math_mode: MslMathMode::Safe,
                        float_functions: MslFloatFunctions::Precise,
                    },
                    &BindingLayout::new(vec![0]),
                );
                assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            }
            assert!(device.lock_pipelines().map.is_empty());
        }

        /// 重複した slot は Metal を呼ぶ前に `InvalidArgument` で拒まれ、表に何も入らない。
        /// 検査そのものは device なしでも `precheck_tests` で確かめる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn duplicate_slots_are_invalid_argument_and_leave_the_table_empty() {
            let device = new_device();
            let r = device.create_pipeline(msl("k"), &BindingLayout::new(vec![0, 1, 0]));
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            assert!(device.lock_pipelines().map.is_empty());
        }

        /// `slots` がカーネルの引数と食い違っても生成は `Ok`。表には `layout` の写しが入る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn mismatched_slots_still_create_and_the_layout_copy_is_stored() {
            let device = new_device();
            let layout = BindingLayout::new(vec![9]);
            let h = device.create_pipeline(msl("k"), &layout).expect("create");
            let pipelines = device.lock_pipelines();
            let entry = pipelines.map.values().next().expect("one entry");
            assert_eq!(entry.1, layout);
            assert_eq!(pipelines.map.len(), 1);
            drop(pipelines);
            assert_eq!(h.__backend_device_id(), device.id);
        }

        /// dispatch の記録・投入の時の積み・完了を、小さなカーネルで確かめる（TASK-775 のポインタ）。
        ///
        /// 結果は CPU で計算した参照とバイトで比べる。待ちは `poll` の繰り返しで、feature に依らない。
        mod dispatch {
            use super::*;
            use fandhe_silicon_core::execution::{Binding, ConstantBinding, ThreadgroupMemory};

            const DISPATCH_KERNELS: &str = "#include <metal_stdlib>\n\
                        using namespace metal;\n\
                        kernel void copy_u32(device const uint* src [[buffer(0)]],\n\
                                                device uint* dst [[buffer(1)]],\n\
                                                uint gid [[thread_position_in_grid]]) {\n\
                            dst[gid] = src[gid];\n\
                        }\n\
                        kernel void add_const(device const uint* src [[buffer(0)]],\n\
                                                device uint* dst [[buffer(1)]],\n\
                                                constant uint& k [[buffer(2)]],\n\
                                                uint gid [[thread_position_in_grid]]) {\n\
                            dst[gid] = src[gid] + k;\n\
                        }\n\
                        kernel void add_one(device const uint* src [[buffer(0)]],\n\
                                            device uint* dst [[buffer(1)]],\n\
                                            uint gid [[thread_position_in_grid]]) {\n\
                            dst[gid] = src[gid] + 1;\n\
                        }\n\
                        kernel void mul_two(device const uint* src [[buffer(0)]],\n\
                                            device uint* dst [[buffer(1)]],\n\
                                            uint gid [[thread_position_in_grid]]) {\n\
                            dst[gid] = src[gid] * 2;\n\
                        }\n\
                        kernel void group_sum(device const uint* src [[buffer(0)]],\n\
                                                device uint* dst [[buffer(1)]],\n\
                                                threadgroup uint* tg [[threadgroup(0)]],\n\
                                                uint gid [[thread_position_in_grid]],\n\
                                                uint lid [[thread_position_in_threadgroup]],\n\
                                                uint group [[threadgroup_position_in_grid]],\n\
                                                uint size [[threads_per_threadgroup]]) {\n\
                            tg[lid] = src[gid];\n\
                            threadgroup_barrier(mem_flags::mem_threadgroup);\n\
                            if (lid == 0) {\n\
                                uint sum = 0;\n\
                                for (uint i = 0; i < size; i++) { sum += tg[i]; }\n\
                                dst[group] = sum;\n\
                            }\n\
                        }\n\
                        kernel void group_mark(device uint* dst [[buffer(0)]],\n\
                                                uint group [[threadgroup_position_in_grid]]) {\n\
                            dst[group] = group + 1;\n\
                        }\n\
                        kernel void skip_unused(device uint* dst [[buffer(0)]],\n\
                                                device uint* unused [[buffer(1)]],\n\
                                                uint gid [[thread_position_in_grid]]) {\n\
                            dst[gid] = gid + 7;\n\
                        }\n";

            fn pipeline(device: &MetalDevice, entry: &str, slots: Vec<u32>) -> PipelineHandle {
                device
                    .create_pipeline(
                        PipelineInput::Msl {
                            source: DISPATCH_KERNELS,
                            entry_point: entry,
                        },
                        &BindingLayout::new(slots),
                    )
                    .expect("create_pipeline")
            }

            fn to_bytes(values: &[u32]) -> Vec<u8> {
                values.iter().flat_map(|v| v.to_le_bytes()).collect()
            }

            fn buffer_of(device: &MetalDevice, values: &[u32]) -> BufferHandle {
                let h = device
                    .allocate(
                        values.len() as u64 * 4,
                        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
                    )
                    .expect("allocate");
                device.upload(&h, 0, &to_bytes(values)).expect("upload");
                h
            }

            fn zeroed(device: &MetalDevice, words: u64) -> BufferHandle {
                device
                    .allocate(
                        words * 4,
                        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
                    )
                    .expect("allocate")
            }

            fn read_u32s(device: &MetalDevice, h: &BufferHandle, words: u64) -> Vec<u32> {
                let bytes = device
                    .read_range("download_blocking", h, 0, words * 4)
                    .expect("read_range");
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| u32::from_le_bytes(*c))
                    .collect()
            }

            /// 10 秒まで `poll` を繰り返し、`Complete` になることを確かめる。
            fn wait_done(device: &MetalDevice, token: SubmitToken) {
                let started = std::time::Instant::now();
                loop {
                    match device.poll(token) {
                        CompletionState::Pending => {}
                        state => {
                            assert_eq!(state, CompletionState::Complete);
                            return;
                        }
                    }
                    assert!(
                        started.elapsed() < std::time::Duration::from_secs(10),
                        "submission did not complete"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }

            fn record_count(device: &MetalDevice, id: u64) -> Option<usize> {
                device.open.lock().get(&id).map(Vec::len)
            }

            fn submit_and_wait(device: &MetalDevice, encoder: CommandEncoder) {
                let token = device.submit(encoder, &[]).expect("submit");
                wait_done(device, token);
            }

            /// COMP-4・COMP-26 のポインタ。0 でない `offset` の位置から読み書きする。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn dispatch_reads_and_writes_at_a_nonzero_binding_offset() {
                let device = new_device();
                let p = pipeline(&device, "copy_u32", vec![0, 1]);
                let input: Vec<u32> = (100..116).collect();
                let src = buffer_of(&device, &input);
                let dst = zeroed(&device, 16);
                let mut enc = device.create_encoder();
                device
                    .dispatch(
                        &mut enc,
                        &p,
                        &[Binding::new(0, &src, 16), Binding::new(1, &dst, 32)],
                        [8, 1, 1],
                    )
                    .expect("dispatch");
                submit_and_wait(&device, enc);
                let mut expected = vec![0_u32; 16];
                expected[8..16].copy_from_slice(&input[4..12]);
                assert_eq!(read_u32s(&device, &dst, 16), expected);
            }

            /// TASK-774 のポインタ（COMP-99・ART-13）。`GEMM_8X8X8` を `Safe` と `Fast` の `MslWithOptions` で作って投入し、
            /// 出力を CPU の参照と比べる。`Safe` は最大絶対誤差が 1e-3 未満のときだけ合格で、`Fast` は誤差を標準出力に出すだけ。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn msl_with_options_gemm_dispatch_matches_reference_for_safe_and_reports_fast() {
                use crate::backend_metal::gemm8_check::{
                    SIDE, inputs, max_abs_error, reference, report_line, safe_is_within_tolerance,
                };
                let device = new_device();
                let (a, b) = inputs();
                let expected = reference(&a, &b);
                let to_words =
                    |values: &[f32]| -> Vec<u32> { values.iter().map(|v| v.to_bits()).collect() };
                let layout = BindingLayout::new(vec![0, 1, 2]);
                for (mode, name) in [(MslMathMode::Safe, "Safe"), (MslMathMode::Fast, "Fast")] {
                    let p = device
                        .create_pipeline(msl_with_options(GEMM_8X8X8, mode), &layout)
                        .expect("create_pipeline");
                    let a_buf = buffer_of(&device, &to_words(&a));
                    let b_buf = buffer_of(&device, &to_words(&b));
                    let c_buf = zeroed(&device, (SIDE * SIDE) as u64);
                    let mut enc = device.create_encoder();
                    device
                        .dispatch_ex(
                            &mut enc,
                            &p,
                            &[
                                Binding::new(0, &a_buf, 0),
                                Binding::new(1, &b_buf, 0),
                                Binding::new(2, &c_buf, 0),
                            ],
                            &[],
                            [1, 1, 1],
                            [SIDE as u32, SIDE as u32, 1],
                            &[],
                        )
                        .expect("dispatch_ex");
                    submit_and_wait(&device, enc);
                    let out: Vec<f32> = read_u32s(&device, &c_buf, (SIDE * SIDE) as u64)
                        .into_iter()
                        .map(f32::from_bits)
                        .collect();
                    let error = max_abs_error(&expected, &out);
                    println!("{}", report_line(name, error));
                    if mode == MslMathMode::Safe {
                        assert!(
                            safe_is_within_tolerance(error),
                            "{}",
                            report_line(name, error)
                        );
                    }
                }
            }

            /// COMP-5・COMP-27 のポインタ。定数の slot が配置に含まれ、カーネルがその値を読む。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn dispatch_passes_a_constant_by_slot() {
                let device = new_device();
                let p = pipeline(&device, "add_const", vec![0, 1, 2]);
                let input: Vec<u32> = (0..8).map(|i| i * 3).collect();
                let src = buffer_of(&device, &input);
                let dst = zeroed(&device, 8);
                let k = 41_u32;
                let k_bytes = k.to_le_bytes();
                let mut enc = device.create_encoder();
                device
                    .dispatch_ex(
                        &mut enc,
                        &p,
                        &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                        &[ConstantBinding::new(2, &k_bytes)],
                        [8, 1, 1],
                        [1, 1, 1],
                        &[],
                    )
                    .expect("dispatch_ex");
                submit_and_wait(&device, enc);
                let expected: Vec<u32> = input.iter().map(|v| v + k).collect();
                assert_eq!(read_u32s(&device, &dst, 8), expected);
            }

            /// `SPECIALIZED_KERNEL` の出力の 2 語を埋めておく値。カーネルが書かない語はこの値のまま残る。
            const UNWRITTEN: u32 = 0xA5A5_A5A5;

            /// `p` を 1 スレッドで 1 回流し、slot 0 の出力の 2 語を返す。
            fn run_two_words(device: &MetalDevice, p: &PipelineHandle) -> Vec<u32> {
                let dst = buffer_of(device, &[UNWRITTEN; 2]);
                let mut enc = device.create_encoder();
                device
                    .dispatch(&mut enc, p, &[Binding::new(0, &dst, 0)], [1, 1, 1])
                    .expect("dispatch");
                submit_and_wait(device, enc);
                read_u32s(device, &dst, 2)
            }

            /// `MslSpecialized` で `SPECIALIZED_KERNEL` のパイプラインを作る。
            fn specialized(device: &MetalDevice, constants: &[FunctionConstant]) -> PipelineHandle {
                device
                    .create_pipeline(
                        PipelineInput::MslSpecialized {
                            source: SPECIALIZED_KERNEL,
                            entry_point: "k",
                            function_constants: constants,
                        },
                        &BindingLayout::new(vec![0]),
                    )
                    .expect("create_pipeline")
            }

            fn u32_constant(index: u32, value: u32) -> FunctionConstant {
                FunctionConstant {
                    index,
                    value: FunctionConstantValue::U32(value),
                }
            }

            fn bool_constant(index: u32, value: bool) -> FunctionConstant {
                FunctionConstant {
                    index,
                    value: FunctionConstantValue::Bool(value),
                }
            }

            /// TASK-773 のポインタ。同じソースを `MslSpecialized` の定数の値だけ変えて作ると、出力がその値どおりに変わる。
            ///
            /// 先に全部のパイプラインを作ってから流すので、後の特殊化が前のパイプラインの値を変えないことも見える。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn msl_specialized_constant_values_decide_the_dispatched_output() {
                let device = new_device();
                let cases = [
                    ((7, true), [7, 1]),
                    ((9, true), [9, 1]),
                    ((9, false), [9, UNWRITTEN]),
                    ((u32::MAX, true), [u32::MAX, 1]),
                ];
                let pipelines: Vec<PipelineHandle> = cases
                    .iter()
                    .map(|((n, b), _)| {
                        specialized(&device, &[u32_constant(0, *n), bool_constant(1, *b)])
                    })
                    .collect();
                for (p, ((n, b), expected)) in pipelines.iter().zip(cases) {
                    let out = run_two_words(&device, p);
                    println!("msl_specialized n={n} b={b} out={out:?}");
                    assert_eq!(out, expected, "n={n} b={b}");
                }
            }

            /// TASK-773 のポインタ。関数に宣言の無い番号の定数は、範囲の端の番号でも出力を変えない。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn msl_specialized_ignores_constants_the_function_does_not_declare() {
                let device = new_device();
                let p = specialized(
                    &device,
                    &[
                        u32_constant(0, 7),
                        bool_constant(1, true),
                        u32_constant(2, 99),
                        u32_constant(65535, 99),
                    ],
                );
                assert_eq!(run_two_words(&device, &p), [7, 1]);
            }

            /// TASK-773 のポインタ。`set_constant` が拒んだ番号と長さは、同じ入れ物に設定済みの値を変えない。
            ///
            /// 範囲の両端（0 と 65535）を宣言したカーネルを、`set_constant` を直に呼んだ値で特殊化して流す。
            /// `create_pipeline` は範囲外の番号をコンパイルの前に拒むので、この再検査には直の呼び出しでだけ届く。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn set_constant_rejections_keep_the_values_used_for_specialization() {
                const EDGES: &str = "#include <metal_stdlib>\n\
                            using namespace metal;\n\
                            constant uint first [[function_constant(0)]];\n\
                            constant uint last [[function_constant(65535)]];\n\
                            kernel void edges(device uint* out [[buffer(0)]]) {\n\
                                out[0] = first;\n\
                                out[1] = last;\n\
                            }\n";
                let device = new_device();
                let layout = BindingLayout::new(vec![0]);

                // 文法の誤ったソースでも、範囲外の番号はコンパイルの失敗より先に返る。
                let r = device.create_pipeline(
                    PipelineInput::MslSpecialized {
                        source: "kernel void edges( {",
                        entry_point: "edges",
                        function_constants: &[u32_constant(65536, 1)],
                    },
                    &layout,
                );
                assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");

                let values = MTLFunctionConstantValues::new();
                let uint = |index: u32, value: u32| {
                    set_constant(&values, index, ConstantKind::UInt, &value.to_ne_bytes())
                };
                uint(0, 11).expect("index 0");
                uint(65535, 22).expect("index 65535");
                for index in [65536, u32::MAX] {
                    let r = uint(index, 33);
                    assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
                }
                for index in [0, 65535] {
                    for bytes in [&[33_u8; 1][..], &[33; 8]] {
                        let r = set_constant(&values, index, ConstantKind::UInt, bytes);
                        assert!(
                            matches!(r, Err(ContractError::BackendFailure { .. })),
                            "{r:?}"
                        );
                    }
                }

                let function = device
                    .device
                    .newLibraryWithSource_options_error(&NSString::from_str(EDGES), None)
                    .expect("library")
                    .newFunctionWithName_constantValues_error(&NSString::from_str("edges"), &values)
                    .expect("specialized function");
                let state = device
                    .device
                    .newComputePipelineStateWithFunction_error(&function)
                    .expect("pipeline state");
                let p = device.register_pipeline(state, &layout).expect("register");
                assert_eq!(run_two_words(&device, &p), [11, 22]);
            }

            /// COMP-6・COMP-30 のポインタ。スレッドグループの数と大きさ、共有メモリの `index` と `bytes` で動く。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn dispatch_runs_the_given_threadgroups_with_threadgroup_memory() {
                let device = new_device();
                let p = pipeline(&device, "group_sum", vec![0, 1]);
                let input: Vec<u32> = (1..=32).collect();
                let src = buffer_of(&device, &input);
                let dst = zeroed(&device, 4);
                let mut enc = device.create_encoder();
                device
                    .dispatch_ex(
                        &mut enc,
                        &p,
                        &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                        &[],
                        [4, 1, 1],
                        [8, 1, 1],
                        &[ThreadgroupMemory::new(0, 32)],
                    )
                    .expect("dispatch_ex");
                submit_and_wait(&device, enc);
                let expected: Vec<u32> = input.chunks(8).map(|c| c.iter().sum()).collect();
                assert_eq!(read_u32s(&device, &dst, 4), expected);
            }

            /// COMP-6・COMP-30 のポインタ。スレッド数を `[1, 1, 1]` と明示した dispatch の全スレッドグループが動く。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn dispatch_with_one_thread_per_threadgroup_marks_every_group() {
                let device = new_device();
                let p = pipeline(&device, "group_mark", vec![0]);
                let dst = zeroed(&device, 6);
                let mut enc = device.create_encoder();
                device
                    .dispatch_ex(
                        &mut enc,
                        &p,
                        &[Binding::new(0, &dst, 0)],
                        &[],
                        [6, 1, 1],
                        [1, 1, 1],
                        &[],
                    )
                    .expect("dispatch_ex");
                submit_and_wait(&device, enc);
                assert_eq!(read_u32s(&device, &dst, 6), vec![1, 2, 3, 4, 5, 6]);
            }

            /// COMP-36 のポインタ。前の出力を次の入力にした 3 回の dispatch が記録の順に動く。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn three_dispatches_in_one_encoder_run_in_recorded_order() {
                let device = new_device();
                let p = pipeline(&device, "add_one", vec![0, 1]);
                let input: Vec<u32> = (10..18).collect();
                let b0 = buffer_of(&device, &input);
                let chain = [
                    b0,
                    zeroed(&device, 8),
                    zeroed(&device, 8),
                    zeroed(&device, 8),
                ];
                let mut enc = device.create_encoder();
                for pair in chain.windows(2) {
                    device
                        .dispatch(
                            &mut enc,
                            &p,
                            &[Binding::new(0, &pair[0], 0), Binding::new(1, &pair[1], 0)],
                            [8, 1, 1],
                        )
                        .expect("dispatch");
                }
                submit_and_wait(&device, enc);
                let expected: Vec<u32> = input.iter().map(|v| v + 3).collect();
                assert_eq!(read_u32s(&device, &chain[3], 8), expected);
            }

            /// COMP-3 のポインタ。同じパイプラインを続けて渡し、別のパイプラインに替えて戻しても結果が参照と一致する。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn repeating_and_switching_pipelines_matches_the_reference() {
                let device = new_device();
                let add = pipeline(&device, "add_one", vec![0, 1]);
                let mul = pipeline(&device, "mul_two", vec![0, 1]);
                let input: Vec<u32> = (0..8).collect();
                let b0 = buffer_of(&device, &input);
                let chain = [
                    b0,
                    zeroed(&device, 8),
                    zeroed(&device, 8),
                    zeroed(&device, 8),
                    zeroed(&device, 8),
                ];
                let mut enc = device.create_encoder();
                for (i, p) in [&add, &add, &mul, &add].into_iter().enumerate() {
                    device
                        .dispatch(
                            &mut enc,
                            p,
                            &[
                                Binding::new(0, &chain[i], 0),
                                Binding::new(1, &chain[i + 1], 0),
                            ],
                            [8, 1, 1],
                        )
                        .expect("dispatch");
                }
                submit_and_wait(&device, enc);
                let expected: Vec<u32> = input.iter().map(|v| (v + 2) * 2 + 1).collect();
                assert_eq!(read_u32s(&device, &chain[4], 8), expected);
            }

            /// COMP-34 のポインタ。簡易版の `dispatch` は、既定の値を渡した `dispatch_ex` と同じ結果になる。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn simple_dispatch_matches_dispatch_ex_with_the_defaults() {
                let device = new_device();
                let p = pipeline(&device, "add_one", vec![0, 1]);
                let input: Vec<u32> = (5..13).collect();
                let src = buffer_of(&device, &input);
                let simple_out = zeroed(&device, 8);
                let ex_out = zeroed(&device, 8);
                let mut a = device.create_encoder();
                device
                    .dispatch(
                        &mut a,
                        &p,
                        &[Binding::new(0, &src, 0), Binding::new(1, &simple_out, 0)],
                        [8, 1, 1],
                    )
                    .expect("dispatch");
                let mut b = device.create_encoder();
                device
                    .dispatch_ex(
                        &mut b,
                        &p,
                        &[Binding::new(0, &src, 0), Binding::new(1, &ex_out, 0)],
                        &[],
                        [8, 1, 1],
                        [1, 1, 1],
                        &[],
                    )
                    .expect("dispatch_ex");
                submit_and_wait(&device, a);
                submit_and_wait(&device, b);
                let simple = device
                    .read_range("download_blocking", &simple_out, 0, 32)
                    .expect("read");
                let ex = device
                    .read_range("download_blocking", &ex_out, 0, 32)
                    .expect("read");
                assert_eq!(simple, ex);
                let expected: Vec<u32> = input.iter().map(|v| v + 1).collect();
                assert_eq!(simple, to_bytes(&expected));
            }

            /// COMP-35 のポインタ。前に束縛した slot を省いた記録は拒まれ、記録の数は増えない。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn omitting_a_previously_bound_slot_is_rejected_and_not_recorded() {
                let device = new_device();
                let p = pipeline(&device, "copy_u32", vec![0, 1]);
                let input: Vec<u32> = (1..9).collect();
                let src = buffer_of(&device, &input);
                let dst = zeroed(&device, 8);
                let mut enc = device.create_encoder();
                let id = enc.__backend_id();
                device
                    .dispatch(
                        &mut enc,
                        &p,
                        &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                        [8, 1, 1],
                    )
                    .expect("dispatch");
                assert_eq!(record_count(&device, id), Some(1));
                let r = device.dispatch(&mut enc, &p, &[Binding::new(0, &src, 0)], [8, 1, 1]);
                match r {
                    Err(ContractError::InvalidArgument(message)) => {
                        assert!(message.contains("slot 1"), "{message}");
                    }
                    other => panic!("unexpected: {other:?}"),
                }
                assert_eq!(record_count(&device, id), Some(1));
                submit_and_wait(&device, enc);
                assert_eq!(read_u32s(&device, &dst, 8), input);
            }

            /// COMP-39 のポインタ。投入の前に束縛したバッファを `free` すると、投入は拒まれて何も積まれない。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn freeing_a_bound_buffer_before_submit_is_rejected_without_submitting() {
                let device = new_device();
                let p = pipeline(&device, "copy_u32", vec![0, 1]);
                let src = buffer_of(&device, &[1, 2, 3, 4]);
                let dst = zeroed(&device, 4);
                let mut enc = device.create_encoder();
                device
                    .dispatch(
                        &mut enc,
                        &p,
                        &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                        [4, 1, 1],
                    )
                    .expect("dispatch");
                device.free(src);
                let before = device.test_submitted_count();
                let r = device.submit(enc, &[]);
                match r {
                    Err(ContractError::InvalidArgument(message)) => {
                        assert!(message.contains("slot 0"), "{message}");
                    }
                    other => panic!("unexpected: {other:?}"),
                }
                assert_eq!(device.test_submitted_count(), before);
                assert_eq!(read_u32s(&device, &dst, 4), vec![0, 0, 0, 0]);
            }

            /// COMP-39 のポインタ。`submit_many` は、どれか 1 つの記録先が当たれば全部を積まない。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn submit_many_with_one_freed_buffer_submits_nothing() {
                let device = new_device();
                let p = pipeline(&device, "add_one", vec![0, 1]);
                let src_a = buffer_of(&device, &[1, 2, 3, 4]);
                let src_b = buffer_of(&device, &[5, 6, 7, 8]);
                let dst_a = zeroed(&device, 4);
                let dst_b = zeroed(&device, 4);
                let mut a = device.create_encoder();
                let mut b = device.create_encoder();
                device
                    .dispatch(
                        &mut a,
                        &p,
                        &[Binding::new(0, &src_a, 0), Binding::new(1, &dst_a, 0)],
                        [4, 1, 1],
                    )
                    .expect("dispatch a");
                device
                    .dispatch(
                        &mut b,
                        &p,
                        &[Binding::new(0, &src_b, 0), Binding::new(1, &dst_b, 0)],
                        [4, 1, 1],
                    )
                    .expect("dispatch b");
                device.free(src_b);
                let before = device.test_submitted_count();
                let r = device.submit_many(vec![a, b], &[], &[]);
                assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
                assert_eq!(device.test_submitted_count(), before);
                assert_eq!(device.test_open_encoder_count(), 0);
                assert_eq!(read_u32s(&device, &dst_a, 4), vec![0, 0, 0, 0]);
                assert_eq!(read_u32s(&device, &dst_b, 4), vec![0, 0, 0, 0]);
            }

            /// COMP-87 のポインタ。長さを超える `offset` は記録の時点で拒まれ、長さちょうどの `offset` は動く。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn an_offset_past_the_length_is_rejected_and_the_exact_length_runs() {
                let device = new_device();
                let p = pipeline(&device, "skip_unused", vec![0, 1]);
                let dst = zeroed(&device, 4);
                let unused = zeroed(&device, 16);
                let mut enc = device.create_encoder();
                let id = enc.__backend_id();
                let r = device.dispatch(
                    &mut enc,
                    &p,
                    &[Binding::new(0, &dst, 0), Binding::new(1, &unused, 68)],
                    [4, 1, 1],
                );
                match r {
                    Err(ContractError::InvalidArgument(message)) => {
                        assert!(message.contains("slot 1"), "{message}");
                    }
                    other => panic!("unexpected: {other:?}"),
                }
                assert_eq!(record_count(&device, id), Some(0));
                device
                    .dispatch(
                        &mut enc,
                        &p,
                        &[Binding::new(0, &dst, 0), Binding::new(1, &unused, 64)],
                        [4, 1, 1],
                    )
                    .expect("dispatch at the exact length");
                submit_and_wait(&device, enc);
                assert_eq!(read_u32s(&device, &dst, 4), vec![7, 8, 9, 10]);
            }

            /// 投入の後・完了の前の `free` は解放の保留に置かれ、完了の後に pool へ回る。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn freeing_a_buffer_of_a_held_submission_keeps_it_until_completion() {
                let device = new_device();
                let held = HeldCommits::new(&device);
                let p = pipeline(&device, "copy_u32", vec![0, 1]);
                let src = buffer_of(&device, &[1, 2, 3, 4]);
                let dst = zeroed(&device, 4);
                let mut enc = device.create_encoder();
                device
                    .dispatch(
                        &mut enc,
                        &p,
                        &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                        [4, 1, 1],
                    )
                    .expect("dispatch");
                let token = device.submit(enc, &[]).expect("submit");
                let held_slot = device.test_slot_of(&dst).expect("slot");
                let pool_before = device.test_pool_len();
                device.free(dst);
                assert_eq!(device.test_pending_release_count(), 1);
                assert_eq!(device.test_pool_len(), pool_before);
                let other = zeroed(&device, 4);
                assert_ne!(device.test_slot_of(&other), Some(held_slot));
                held.release();
                wait_done(&device, token);
                assert_eq!(device.test_pending_release_count(), 0);
                assert_eq!(device.test_pool_len(), pool_before + 1);
            }

            /// 使用中のバッファの `upload`・`download_async`・`read_range` は拒まれ、完了の後は通る。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn reads_and_writes_of_an_in_use_buffer_are_rejected_until_completion() {
                let device = new_device();
                let held = HeldCommits::new(&device);
                let p = pipeline(&device, "copy_u32", vec![0, 1]);
                let input = [11_u32, 12, 13, 14];
                let src = buffer_of(&device, &input);
                let dst = zeroed(&device, 4);
                let mut enc = device.create_encoder();
                device
                    .dispatch(
                        &mut enc,
                        &p,
                        &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                        [4, 1, 1],
                    )
                    .expect("dispatch");
                let token = device.submit(enc, &[]).expect("submit");
                let r = device.upload(&dst, 0, &[0xFF; 16]);
                assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
                type Downloads = Arc<Mutex<Vec<Result<Vec<u8>, ContractError>>>>;
                let seen: Downloads = Arc::new(Mutex::new(Vec::new()));
                let sink = Arc::clone(&seen);
                device.download_async(
                    &dst,
                    0,
                    16,
                    Box::new(move |result| sink.lock().expect("lock").push(result)),
                );
                {
                    let calls = seen.lock().expect("lock");
                    assert_eq!(calls.len(), 1);
                    assert!(
                        matches!(calls[0], Err(ContractError::InvalidArgument(_))),
                        "{:?}",
                        calls[0]
                    );
                }
                let r = device.read_range("download_blocking", &dst, 0, 16);
                assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
                held.release();
                wait_done(&device, token);
                assert_eq!(read_u32s(&device, &dst, 4), input);
                device.upload(&dst, 0, &[0xAB; 16]).expect("upload");
                assert_eq!(
                    device
                        .read_range("download_blocking", &dst, 0, 16)
                        .expect("read"),
                    vec![0xAB; 16]
                );
            }

            /// 使用中のバッファの `download_blocking` は拒まれ、完了の後は通る。
            #[cfg(feature = "native-blocking-wait")]
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn download_blocking_of_an_in_use_buffer_is_rejected_until_completion() {
                let device = new_device();
                let held = HeldCommits::new(&device);
                let p = pipeline(&device, "copy_u32", vec![0, 1]);
                let src = buffer_of(&device, &[21, 22, 23, 24]);
                let dst = zeroed(&device, 4);
                let mut enc = device.create_encoder();
                device
                    .dispatch(
                        &mut enc,
                        &p,
                        &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                        [4, 1, 1],
                    )
                    .expect("dispatch");
                let token = device.submit(enc, &[]).expect("submit");
                let r = device.download_blocking(&dst, 0, 16);
                assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
                held.release();
                wait_done(&device, token);
                let bytes = device.download_blocking(&dst, 0, 16).expect("download");
                assert_eq!(bytes, to_bytes(&[21, 22, 23, 24]));
            }

            /// `submit_many` の 2 つの記録先は 1 つの印で両方の結果がそろい、投入の数は 1 だけ増える。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn submit_many_with_two_encoders_completes_both_with_one_token() {
                let device = new_device();
                let p = pipeline(&device, "add_one", vec![0, 1]);
                let in_a: Vec<u32> = (0..8).collect();
                let in_b: Vec<u32> = (50..58).collect();
                let src_a = buffer_of(&device, &in_a);
                let src_b = buffer_of(&device, &in_b);
                let dst_a = zeroed(&device, 8);
                let dst_b = zeroed(&device, 8);
                let mut a = device.create_encoder();
                let mut b = device.create_encoder();
                device
                    .dispatch(
                        &mut a,
                        &p,
                        &[Binding::new(0, &src_a, 0), Binding::new(1, &dst_a, 0)],
                        [8, 1, 1],
                    )
                    .expect("dispatch a");
                device
                    .dispatch(
                        &mut b,
                        &p,
                        &[Binding::new(0, &src_b, 0), Binding::new(1, &dst_b, 0)],
                        [8, 1, 1],
                    )
                    .expect("dispatch b");
                let before = device.test_submitted_count();
                let token = device
                    .submit_many(vec![a, b], &[], &[])
                    .expect("submit_many");
                wait_done(&device, token);
                assert_eq!(device.test_submitted_count(), before + 1);
                let exp_a: Vec<u32> = in_a.iter().map(|v| v + 1).collect();
                let exp_b: Vec<u32> = in_b.iter().map(|v| v + 1).collect();
                assert_eq!(read_u32s(&device, &dst_a, 8), exp_a);
                assert_eq!(read_u32s(&device, &dst_b, 8), exp_b);
            }

            /// COMP-35・COMP-87 のポインタ。記録の時点の拒否は、どれも記録先の記録を変えない。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn record_time_rejections_leave_the_encoder_records_unchanged() {
                let device = new_device();
                let other = new_device();
                let p = pipeline(&device, "copy_u32", vec![0, 1]);
                let foreign_p = pipeline(&other, "copy_u32", vec![0, 1]);
                let src = buffer_of(&device, &[1, 2, 3, 4]);
                let dst = zeroed(&device, 4);
                let foreign_buf = zeroed(&other, 4);
                let ok = [Binding::new(0, &src, 0), Binding::new(1, &dst, 0)];

                let mut enc = device.create_encoder();
                let id = enc.__backend_id();
                device
                    .dispatch(&mut enc, &p, &ok, [4, 1, 1])
                    .expect("dispatch");
                assert_eq!(record_count(&device, id), Some(1));

                let r = device.dispatch(&mut enc, &foreign_p, &ok, [4, 1, 1]);
                assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{r:?}");

                let r = device.dispatch(
                    &mut enc,
                    &p,
                    &[Binding::new(0, &foreign_buf, 0), Binding::new(1, &dst, 0)],
                    [4, 1, 1],
                );
                assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{r:?}");

                let forged = PipelineHandle::__backend_new(p.__backend_id() + 1000, device.id);
                let r = device.dispatch(&mut enc, &forged, &ok, [4, 1, 1]);
                assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");

                let r = device.dispatch(&mut enc, &p, &ok, [4, 0, 1]);
                assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");

                let device_max_width =
                    u32::try_from(device.device.maxThreadsPerThreadgroup().width)
                        .expect("width fits u32");
                let r = device.dispatch_ex(
                    &mut enc,
                    &p,
                    &ok,
                    &[],
                    [1, 1, 1],
                    [device_max_width, 2, 1],
                    &[],
                );
                assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");

                let mut done = device.create_encoder();
                let done_id = done.__backend_id();
                device
                    .dispatch(&mut done, &p, &ok, [4, 1, 1])
                    .expect("dispatch");
                submit_and_wait(&device, done);
                let mut stale = CommandEncoder::__backend_new(done_id, None);
                let r = device.dispatch(&mut stale, &p, &ok, [4, 1, 1]);
                assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");

                assert_eq!(record_count(&device, id), Some(1));
                submit_and_wait(&device, enc);
                assert_eq!(read_u32s(&device, &dst, 4), vec![1, 2, 3, 4]);
            }

            use fandhe_silicon_core::execution::DType;

            /// `dispatch_checked` の試験が使うカーネル。`DISPATCH_KERNELS` とは別に持つ。
            const CHECKED_KERNELS: &str = "#include <metal_stdlib>\n\
                        using namespace metal;\n\
                        kernel void gemm_f32(device const float* a [[buffer(0)]],\n\
                            device const float* b [[buffer(1)]],\n\
                            device float* c [[buffer(2)]],\n\
                            constant uint* dims [[buffer(3)]],\n\
                            uint2 gid [[thread_position_in_grid]]) {\n\
                            uint m = dims[0];\n\
                            uint n = dims[1];\n\
                            uint k = dims[2];\n\
                            if (gid.y >= m || gid.x >= n) { return; }\n\
                            float acc = 0.0;\n\
                            for (uint i = 0; i < k; i++) { acc += a[gid.y * k + i] * b[i * n + gid.x]; }\n\
                            c[gid.y * n + gid.x] = acc;\n\
                        }\n\
                        kernel void noop() {}\n";

            fn checked_pipeline(
                device: &MetalDevice,
                entry: &str,
                slots: Vec<u32>,
            ) -> PipelineHandle {
                device
                    .create_pipeline(
                        PipelineInput::Msl {
                            source: CHECKED_KERNELS,
                            entry_point: entry,
                        },
                        &BindingLayout::new(slots),
                    )
                    .expect("create_pipeline")
            }

            fn decl<'a>(
                slot: u32,
                dtype: DType,
                shape: &'a [u64],
                alignment: u32,
            ) -> OperandSpec<'a> {
                OperandSpec {
                    slot,
                    dtype,
                    shape,
                    stride: &[],
                    alignment,
                }
            }

            fn rejected_with(r: &Result<(), ContractError>, prefix: &str) -> bool {
                matches!(r, Err(ContractError::InvalidArgument(m)) if m.starts_with(prefix))
            }

            /// 次元を `[4, 1, 1]`・`[1, 1, 1]` に固定して `dispatch_checked` を呼ぶ。
            fn checked_run(
                device: &MetalDevice,
                enc: &mut CommandEncoder,
                p: &PipelineHandle,
                bindings: &[Binding<'_>],
                consts: &[ConstantBinding<'_>],
                declared: &[OperandSpec<'_>],
            ) -> Result<(), ContractError> {
                device.dispatch_checked(
                    enc,
                    p,
                    bindings,
                    consts,
                    declared,
                    [4, 1, 1],
                    [1, 1, 1],
                    &[],
                )
            }

            /// BIND-50 のポインタ。長さ 0 の次元の宣言は、表に無いハンドルを束縛していても C8 で拒む。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn dispatch_checked_rejects_a_zero_length_gemm_before_looking_up_handles() {
                let device = new_device();
                let p = checked_pipeline(&device, "gemm_f32", vec![0, 1, 2, 3]);
                let missing = BufferHandle::__backend_new(
                    device.generation(),
                    u64::MAX,
                    device.id,
                    16,
                    BufferUsage::empty(),
                );
                let dims = to_bytes(&[0, 4, 4]);
                let bindings = [
                    Binding::new(0, &missing, 0),
                    Binding::new(1, &missing, 0),
                    Binding::new(2, &missing, 0),
                ];
                let consts = [ConstantBinding::new(3, &dims)];
                let (a, b, c, d) = ([0u64, 4], [4u64, 4], [0u64, 4], [3u64]);
                let declared = [
                    decl(0, DType::F32, &a, 0),
                    decl(1, DType::F32, &b, 0),
                    decl(2, DType::F32, &c, 0),
                    decl(3, DType::U32, &d, 0),
                ];
                let mut enc = device.create_encoder();
                let id = enc.__backend_id();
                let before = device.test_submitted_count();
                let r = device.dispatch_checked(
                    &mut enc,
                    &p,
                    &bindings,
                    &consts,
                    &declared,
                    [1, 1, 1],
                    [1, 1, 1],
                    &[],
                );
                assert!(rejected_with(&r, "C8:"), "{r:?}");
                assert_eq!(record_count(&device, id), Some(0));
                assert_eq!(device.test_submitted_count(), before);
            }

            /// BIND-52 のポインタ。バッファの実際の長さを超える宣言は C4 で拒む。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn dispatch_checked_rejects_a_declaration_larger_than_the_buffer() {
                let device = new_device();
                let p = pipeline(&device, "group_mark", vec![0]);
                let buf = zeroed(&device, 4);
                let shape = [100u64];
                let declared = [decl(0, DType::F32, &shape, 0)];
                let mut enc = device.create_encoder();
                let id = enc.__backend_id();
                let r = device.dispatch_checked(
                    &mut enc,
                    &p,
                    &[Binding::new(0, &buf, 0)],
                    &[],
                    &declared,
                    [4, 1, 1],
                    [1, 1, 1],
                    &[],
                );
                assert!(rejected_with(&r, "C4:"), "{r:?}");
                assert_eq!(record_count(&device, id), Some(0));
            }

            /// BIND-61 のポインタ。上限を 1 バイト超える宣言は C8、上限ちょうどは通る。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn dispatch_checked_rejects_one_byte_over_the_limit_and_runs_at_the_limit() {
                let device = new_device();
                let p = checked_pipeline(&device, "noop", vec![]);
                let limit = device.limits().max_buffer_bytes;
                let over = [limit.checked_add(1).expect("limit plus one")];
                let at = [limit];
                let mut enc = device.create_encoder();
                let id = enc.__backend_id();
                let declared_over = [decl(0, DType::Bool, &over, 0)];
                let r = device.dispatch_checked(
                    &mut enc,
                    &p,
                    &[],
                    &[],
                    &declared_over,
                    [1, 1, 1],
                    [1, 1, 1],
                    &[],
                );
                assert!(rejected_with(&r, "C8:"), "{r:?}");
                assert_eq!(record_count(&device, id), Some(0));
                let declared_at = [decl(0, DType::Bool, &at, 0)];
                let r = device.dispatch_checked(
                    &mut enc,
                    &p,
                    &[],
                    &[],
                    &declared_at,
                    [1, 1, 1],
                    [1, 1, 1],
                    &[],
                );
                assert_eq!(r, Ok(()));
                assert_eq!(record_count(&device, id), Some(1));
            }

            /// 表の項目と合わないハンドルは、通る宣言でも `dispatch_ex` の前に拒む。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn dispatch_checked_rejects_handles_that_do_not_match_the_table() {
                let device = new_device();
                let other = new_device();
                let p = pipeline(&device, "group_mark", vec![0]);
                let h = zeroed(&device, 4);
                let foreign = zeroed(&other, 4);
                let copy = |id: u64, generation: u64, size: u64| {
                    BufferHandle::__backend_new(
                        generation,
                        id,
                        h.__backend_device_id(),
                        size,
                        BufferUsage::empty(),
                    )
                };
                let bigger = copy(h.__backend_id(), h.__backend_generation(), 400);
                let smaller = copy(h.__backend_id(), h.__backend_generation(), 4);
                let next_generation = copy(
                    h.__backend_id(),
                    h.__backend_generation().checked_add(1).expect("generation"),
                    h.size(),
                );
                let unknown = copy(u64::MAX, h.__backend_generation(), h.size());
                let shape = [4u64];
                let declared = [decl(0, DType::F32, &shape, 0)];
                let mut enc = device.create_encoder();
                let id = enc.__backend_id();
                for bad in [&bigger, &smaller, &next_generation, &unknown] {
                    let r = device.dispatch_checked(
                        &mut enc,
                        &p,
                        &[Binding::new(0, bad, 0)],
                        &[],
                        &declared,
                        [4, 1, 1],
                        [1, 1, 1],
                        &[],
                    );
                    assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
                    assert_eq!(record_count(&device, id), Some(0));
                }
                let r = device.dispatch_checked(
                    &mut enc,
                    &p,
                    &[Binding::new(0, &foreign, 0)],
                    &[],
                    &declared,
                    [4, 1, 1],
                    [1, 1, 1],
                    &[],
                );
                assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{r:?}");
                assert_eq!(record_count(&device, id), Some(0));
                let r = device.dispatch_checked(
                    &mut enc,
                    &p,
                    &[Binding::new(0, &h, 0)],
                    &[],
                    &declared,
                    [4, 1, 1],
                    [1, 1, 1],
                    &[],
                );
                assert_eq!(r, Ok(()));
                assert_eq!(record_count(&device, id), Some(1));
            }

            /// C5・C6・C7（4 通り）・C8 の入力は、記録の前に拒む。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn dispatch_checked_rejects_c5_c6_c7_and_c8_before_recording() {
                let device = new_device();
                let copy = pipeline(&device, "copy_u32", vec![0, 1]);
                let add = pipeline(&device, "add_const", vec![0, 1, 2]);
                let src = buffer_of(&device, &(0..16).collect::<Vec<u32>>());
                let dst = zeroed(&device, 16);
                let shape = [4u64];
                let shape_u32 = [3u64];
                let shape_one = [1u64];
                let shape_max = [u64::MAX];
                let four = [0u8; 4];
                let eight = [0u8; 8];
                let mut enc = device.create_encoder();
                let id = enc.__backend_id();

                // C5: offset が宣言の alignment の倍数でない。
                let declared = [
                    decl(0, DType::F32, &shape, 0),
                    decl(1, DType::F32, &shape, 16),
                ];
                let r = checked_run(
                    &device,
                    &mut enc,
                    &copy,
                    &[Binding::new(0, &src, 0), Binding::new(1, &dst, 4)],
                    &[],
                    &declared,
                );
                assert!(rejected_with(&r, "C5:"), "{r:?}");
                assert_eq!(record_count(&device, id), Some(0));

                // C6: 定数の大きさが宣言と合わない。
                let declared = [
                    decl(0, DType::F32, &shape, 0),
                    decl(1, DType::F32, &shape, 0),
                    decl(2, DType::U32, &shape_u32, 0),
                ];
                let r = checked_run(
                    &device,
                    &mut enc,
                    &add,
                    &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                    &[ConstantBinding::new(2, &eight)],
                    &declared,
                );
                assert!(rejected_with(&r, "C6:"), "{r:?}");
                assert_eq!(record_count(&device, id), Some(0));

                // C7: 宣言に無い束縛・同じ slot の束縛が 2 件・宣言に無い定数・束縛と定数の重なり。
                let one = [decl(0, DType::F32, &shape, 0)];
                let one_u32 = [decl(0, DType::U32, &shape_one, 0)];
                let r = checked_run(
                    &device,
                    &mut enc,
                    &copy,
                    &[Binding::new(0, &src, 0), Binding::new(5, &dst, 0)],
                    &[],
                    &one,
                );
                assert!(rejected_with(&r, "C7:"), "{r:?}");
                let r = checked_run(
                    &device,
                    &mut enc,
                    &copy,
                    &[Binding::new(0, &src, 0), Binding::new(0, &dst, 0)],
                    &[],
                    &one,
                );
                assert!(rejected_with(&r, "C7:"), "{r:?}");
                let r = checked_run(
                    &device,
                    &mut enc,
                    &copy,
                    &[Binding::new(0, &src, 0)],
                    &[ConstantBinding::new(9, &four)],
                    &one,
                );
                assert!(rejected_with(&r, "C7:"), "{r:?}");
                let r = checked_run(
                    &device,
                    &mut enc,
                    &copy,
                    &[Binding::new(0, &src, 0)],
                    &[ConstantBinding::new(0, &four)],
                    &one_u32,
                );
                assert!(rejected_with(&r, "C7:"), "{r:?}");
                assert_eq!(record_count(&device, id), Some(0));

                // C8: 要素数の積があふれる。
                let declared = [decl(0, DType::F32, &shape_max, 0)];
                let r = checked_run(
                    &device,
                    &mut enc,
                    &copy,
                    &[Binding::new(0, &src, 0)],
                    &[],
                    &declared,
                );
                assert!(rejected_with(&r, "C8:"), "{r:?}");
                assert_eq!(record_count(&device, id), Some(0));
            }

            /// ちょうどの宣言は `dispatch_ex` に渡り、投入した出力が入力と一致する。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn dispatch_checked_passes_an_exact_declaration_to_the_dispatch() {
                let device = new_device();
                let p = pipeline(&device, "copy_u32", vec![0, 1]);
                let input: Vec<u32> = (200..216).collect();
                let src = buffer_of(&device, &input);
                let dst = zeroed(&device, 16);
                let shape = [16u64];
                let declared = [
                    decl(0, DType::U32, &shape, 0),
                    decl(1, DType::U32, &shape, 0),
                ];
                let mut enc = device.create_encoder();
                let id = enc.__backend_id();
                let r = device.dispatch_checked(
                    &mut enc,
                    &p,
                    &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                    &[],
                    &declared,
                    [16, 1, 1],
                    [1, 1, 1],
                    &[],
                );
                assert_eq!(r, Ok(()));
                assert_eq!(record_count(&device, id), Some(1));
                submit_and_wait(&device, enc);
                assert_eq!(read_u32s(&device, &dst, 16), input);
            }

            /// 新しい確保と、解放後に再利用した確保のハンドルは、その大きさの宣言で通る。
            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn dispatch_checked_accepts_fresh_and_reused_allocations() {
                let device = new_device();
                let p = pipeline(&device, "group_mark", vec![0]);
                for len in [4u64, 12, 4100] {
                    let shape = [len];
                    let declared = [decl(0, DType::Bool, &shape, 0)];
                    let fresh = device
                        .allocate(len, BufferUsage::empty())
                        .expect("allocate");
                    {
                        let mut enc = device.create_encoder();
                        let r = device.dispatch_checked(
                            &mut enc,
                            &p,
                            &[Binding::new(0, &fresh, 0)],
                            &[],
                            &declared,
                            [1, 1, 1],
                            [1, 1, 1],
                            &[],
                        );
                        assert_eq!(r, Ok(()), "len {len}");
                    }
                    device.free(fresh);
                    let before = device.test_pool_reuse_count();
                    let reused = device
                        .allocate(len, BufferUsage::empty())
                        .expect("allocate");
                    assert_eq!(device.test_pool_reuse_count(), before + 1, "len {len}");
                    let mut enc = device.create_encoder();
                    let r = device.dispatch_checked(
                        &mut enc,
                        &p,
                        &[Binding::new(0, &reused, 0)],
                        &[],
                        &declared,
                        [1, 1, 1],
                        [1, 1, 1],
                        &[],
                    );
                    assert_eq!(r, Ok(()), "len {len}");
                }
            }

            /// TASK-492 のポインタ。事前にコンパイルした metallib と binary archive から作る経路の device の試験。
            #[cfg(feature = "artifact-inspection")]
            mod metallib {
                use super::*;
                use fandhe_silicon_core::execution::DType;
                use std::path::{Path, PathBuf};
                use std::sync::atomic::{AtomicU64, Ordering};

                static NEXT_SCRATCH: AtomicU64 = AtomicU64::new(0);

                /// 試験ごとに新しく作る一時のディレクトリ。`Drop` で中身ごと消す。
                struct ScratchDir {
                    path: PathBuf,
                }

                impl ScratchDir {
                    fn new(tag: &str) -> Self {
                        let n = NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed);
                        let path = std::env::temp_dir().join(format!(
                            "fandhe-silicon-{}-{}-{}",
                            std::process::id(),
                            tag,
                            n
                        ));
                        std::fs::create_dir(&path).expect("create scratch dir");
                        Self { path }
                    }

                    fn path(&self) -> &Path {
                        &self.path
                    }
                }

                impl Drop for ScratchDir {
                    fn drop(&mut self) {
                        let _ = std::fs::remove_dir_all(&self.path);
                    }
                }

                /// `source` を `.metal` に書いて metallib にし、`.metal` と `.air` を消して metallib のパスを返す。
                fn build_metallib(dir: &ScratchDir, name: &str, source: &str) -> PathBuf {
                    let metal = dir.path().join(format!("{name}.metal"));
                    let air = dir.path().join(format!("{name}.air"));
                    let lib = dir.path().join(format!("{name}.metallib"));
                    std::fs::write(&metal, source).expect("write metal source");
                    let compiled = std::process::Command::new("/usr/bin/xcrun")
                        .args([
                            "-sdk",
                            "macosx",
                            "metal",
                            "-c",
                            "-fmetal-math-mode=safe",
                            "-o",
                        ])
                        .arg(&air)
                        .arg(&metal)
                        .output()
                        .expect("run xcrun metal");
                    assert!(
                        compiled.status.success(),
                        "metal failed: {}",
                        String::from_utf8_lossy(&compiled.stderr)
                    );
                    let linked = std::process::Command::new("/usr/bin/xcrun")
                        .args(["-sdk", "macosx", "metallib", "-o"])
                        .arg(&lib)
                        .arg(&air)
                        .output()
                        .expect("run xcrun metallib");
                    assert!(
                        linked.status.success(),
                        "metallib failed: {}",
                        String::from_utf8_lossy(&linked.stderr)
                    );
                    std::fs::remove_file(&metal).expect("remove metal source");
                    std::fs::remove_file(&air).expect("remove air");
                    assert!(!metal.exists());
                    assert!(!air.exists());
                    lib
                }

                /// 行列積（`gemm_f32`）。各要素は 0 から `k` の昇順に `fma` で積む。
                const GEMM_MSL: &str = "#include <metal_stdlib>\n\
                        using namespace metal;\n\
                        struct GemmDims { uint m; uint k; uint n; };\n\
                        kernel void gemm_f32(device const float* a [[buffer(0)]],\n\
                                            device const float* b [[buffer(1)]],\n\
                                            device float* c [[buffer(2)]],\n\
                                            constant GemmDims& dims [[buffer(3)]],\n\
                                            uint2 gid [[thread_position_in_grid]]) {\n\
                            uint col = gid.x;\n\
                            uint row = gid.y;\n\
                            if (row >= dims.m || col >= dims.n) { return; }\n\
                            float acc = 0.0f;\n\
                            for (uint i = 0; i < dims.k; i++) {\n\
                                acc = fma(a[row * dims.k + i], b[i * dims.n + col], acc);\n\
                            }\n\
                            c[row * dims.n + col] = acc;\n\
                        }\n";

                /// ReLU（`relu_f32`）。`x > 0` ならそのまま、そうでなければ 0。
                const RELU_MSL: &str = "#include <metal_stdlib>\n\
                        using namespace metal;\n\
                        kernel void relu_f32(device const float* x [[buffer(0)]],\n\
                                            device float* y [[buffer(1)]],\n\
                                            constant uint& len [[buffer(2)]],\n\
                                            uint gid [[thread_position_in_grid]]) {\n\
                            if (gid >= len) { return; }\n\
                            y[gid] = x[gid] > 0.0f ? x[gid] : 0.0f;\n\
                        }\n";

                /// 部分 Top-k（`topk_f32`）。スレッド 0 だけが選ぶ。有限でないスコアは外し、
                /// f32 の全順序の降順（同点は添字の昇順）で先頭 `min(k, 有限の件数)` 件と件数を書く。
                const TOPK_MSL: &str = "#include <metal_stdlib>\n\
                        using namespace metal;\n\
                        struct TopkParams { uint len; uint k; };\n\
                        static int order_key(float s) {\n\
                            int v = as_type<int>(s);\n\
                            if (v < 0) { v ^= 0x7fffffff; }\n\
                            return v;\n\
                        }\n\
                        kernel void topk_f32(device const float* scores [[buffer(0)]],\n\
                                            device uint* out_slots [[buffer(1)]],\n\
                                            device float* out_scores [[buffer(2)]],\n\
                                            device uint* out_count [[buffer(3)]],\n\
                                            constant TopkParams& params [[buffer(4)]],\n\
                                            uint gid [[thread_position_in_grid]]) {\n\
                            if (gid != 0) { return; }\n\
                            uint finite = 0;\n\
                            for (uint i = 0; i < params.len; i++) {\n\
                                if (isfinite(scores[i])) { finite++; }\n\
                            }\n\
                            uint want = min(params.k, finite);\n\
                            int prev_key = 0;\n\
                            uint prev_idx = 0;\n\
                            for (uint r = 0; r < want; r++) {\n\
                                bool found = false;\n\
                                int best_key = 0;\n\
                                uint best_idx = 0;\n\
                                for (uint i = 0; i < params.len; i++) {\n\
                                    float s = scores[i];\n\
                                    if (!isfinite(s)) { continue; }\n\
                                    int key = order_key(s);\n\
                                    if (r > 0 && !(key < prev_key || (key == prev_key && i > prev_idx))) { continue; }\n\
                                    if (!found || key > best_key) {\n\
                                        found = true;\n\
                                        best_key = key;\n\
                                        best_idx = i;\n\
                                    }\n\
                                }\n\
                                out_slots[r] = best_idx;\n\
                                out_scores[r] = scores[best_idx];\n\
                                prev_key = best_key;\n\
                                prev_idx = best_idx;\n\
                            }\n\
                            out_count[0] = want;\n\
                        }\n";

                /// binary archive の試験用に、同じ形の入口を 2 つ持つ。
                const ARCHIVE_MSL: &str = "#include <metal_stdlib>\n\
                        using namespace metal;\n\
                        kernel void archived_copy(device const uint* src [[buffer(0)]],\n\
                                                device uint* dst [[buffer(1)]],\n\
                                                uint gid [[thread_position_in_grid]]) {\n\
                            dst[gid] = src[gid];\n\
                        }\n\
                        kernel void unarchived_copy(device const uint* src [[buffer(0)]],\n\
                                                    device uint* dst [[buffer(1)]],\n\
                                                    uint gid [[thread_position_in_grid]]) {\n\
                            dst[gid] = src[gid];\n\
                        }\n";

                fn spec<'a>(
                    slot: u32,
                    dtype: DType,
                    shape: &'a [u64],
                    stride: &'a [i64],
                ) -> OperandSpec<'a> {
                    OperandSpec {
                        slot,
                        dtype,
                        shape,
                        stride,
                        alignment: 4,
                    }
                }

                /// 宣言から作り、表の件数が 1 増えることを確かめる。
                fn builds_and_grows_table(
                    device: &MetalDevice,
                    lib: &Path,
                    entry: &str,
                    declared: &[OperandSpec<'_>],
                ) {
                    let hooks = device.artifact_hooks().expect("artifact hooks");
                    let before = device.lock_pipelines().map.len();
                    hooks
                        .create_pipeline_checked_from_metallib(lib, entry, declared)
                        .expect("create from metallib");
                    assert_eq!(device.lock_pipelines().map.len(), before + 1, "{entry}");
                }

                /// 書き出した archive のパスとバイト列を返す。
                fn archive_of(
                    device: &MetalDevice,
                    dir: &ScratchDir,
                    entry: &str,
                ) -> (PathBuf, Vec<u8>) {
                    let hooks = device.artifact_hooks().expect("artifact hooks");
                    let path = dir.path().join("copy.archive");
                    let bytes = hooks
                        .compile_and_write_binary_archive(
                            ARCHIVE_MSL,
                            entry,
                            MslMathMode::Safe,
                            &path,
                        )
                        .expect("write archive");
                    (path, bytes)
                }

                /// ART-58 のポインタ。GEMM・Top-k・ReLU の metallib から、引数と同じ数の宣言でパイプラインが作られ、表が 1 ずつ増える。
                #[test]
                #[ignore = "touches the Metal device; run only in a dedicated device session"]
                fn gemm_topk_and_relu_build_from_their_metallibs() {
                    let device = new_device();
                    let dir = ScratchDir::new("three");
                    let m4: &[u64] = &[4, 4];
                    let rm4: &[i64] = &[4, 1];
                    let gemm = build_metallib(&dir, "gemm", GEMM_MSL);
                    let declared = [
                        spec(0, DType::F32, m4, rm4),
                        spec(1, DType::F32, m4, rm4),
                        spec(2, DType::F32, m4, rm4),
                        spec(3, DType::U32, &[3], &[1]),
                    ];
                    builds_and_grows_table(&device, &gemm, "gemm_f32", &declared);

                    let topk = build_metallib(&dir, "topk", TOPK_MSL);
                    let declared = [
                        spec(0, DType::F32, &[8], &[1]),
                        spec(1, DType::U32, &[3], &[1]),
                        spec(2, DType::F32, &[3], &[1]),
                        spec(3, DType::U32, &[1], &[1]),
                        spec(4, DType::U32, &[2], &[1]),
                    ];
                    builds_and_grows_table(&device, &topk, "topk_f32", &declared);

                    let relu = build_metallib(&dir, "relu", RELU_MSL);
                    let declared = [
                        spec(0, DType::F32, &[8], &[1]),
                        spec(1, DType::F32, &[8], &[1]),
                        spec(2, DType::U32, &[1], &[1]),
                    ];
                    builds_and_grows_table(&device, &relu, "relu_f32", &declared);
                }

                /// ART-58 のポインタ。`.metal` と `.air` が無い状態でも、metallib だけからパイプラインが作られる。
                #[test]
                #[ignore = "touches the Metal device; run only in a dedicated device session"]
                fn a_metallib_builds_after_its_source_and_air_are_removed() {
                    let device = new_device();
                    let dir = ScratchDir::new("sourceless");
                    let lib = build_metallib(&dir, "relu", RELU_MSL);
                    assert!(!dir.path().join("relu.metal").exists());
                    assert!(!dir.path().join("relu.air").exists());
                    let declared = [
                        spec(0, DType::F32, &[8], &[1]),
                        spec(1, DType::F32, &[8], &[1]),
                        spec(2, DType::U32, &[1], &[1]),
                    ];
                    builds_and_grows_table(&device, &lib, "relu_f32", &declared);
                }

                /// metallib に無い入口の名前は `ArtifactRejected`（`metallib`）で、表は変わらない。
                #[test]
                #[ignore = "touches the Metal device; run only in a dedicated device session"]
                fn an_entry_point_missing_from_the_metallib_is_rejected() {
                    let device = new_device();
                    let dir = ScratchDir::new("missing-entry");
                    let lib = build_metallib(&dir, "relu", RELU_MSL);
                    let hooks = device.artifact_hooks().expect("artifact hooks");
                    let before = device.lock_pipelines().map.len();
                    let declared = [spec(0, DType::F32, &[8], &[1])];
                    assert!(matches!(
                        hooks.create_pipeline_checked_from_metallib(
                            &lib,
                            "no_such_entry",
                            &declared
                        ),
                        Err(ContractError::ArtifactRejected {
                            kind: "metallib",
                            ..
                        })
                    ));
                    assert_eq!(device.lock_pipelines().map.len(), before);
                }

                /// shape と stride の次元数が違う宣言は `C3:` で始まる `InvalidArgument` で、表は変わらない。
                #[test]
                #[ignore = "touches the Metal device; run only in a dedicated device session"]
                fn mismatched_shape_and_stride_dimensions_are_rejected_by_c3() {
                    let device = new_device();
                    let dir = ScratchDir::new("c3");
                    let lib = build_metallib(&dir, "relu", RELU_MSL);
                    let hooks = device.artifact_hooks().expect("artifact hooks");
                    let before = device.lock_pipelines().map.len();
                    let declared = [
                        spec(0, DType::F32, &[4, 4], &[1]),
                        spec(1, DType::F32, &[8], &[1]),
                        spec(2, DType::U32, &[1], &[1]),
                    ];
                    match hooks.create_pipeline_checked_from_metallib(&lib, "relu_f32", &declared) {
                        Err(ContractError::InvalidArgument(m)) => {
                            assert!(m.starts_with("C3:"), "{m}");
                        }
                        other => panic!("unexpected: {:?}", other.map(|_| ())),
                    }
                    assert_eq!(device.lock_pipelines().map.len(), before);
                }

                /// 書き出した binary archive のバイト列は、空でなく、ファイルの中身と同じ。
                #[test]
                #[ignore = "touches the Metal device; run only in a dedicated device session"]
                fn the_written_binary_archive_matches_the_file() {
                    let device = new_device();
                    let dir = ScratchDir::new("archive-bytes");
                    let (path, bytes) = archive_of(&device, &dir, "archived_copy");
                    assert!(!bytes.is_empty());
                    assert_eq!(std::fs::read(&path).expect("read archive"), bytes);
                }

                /// archive に入れた入口は、`fail_on_archive_miss` が `true` でもパイプラインが作られ、表が 1 増える。
                #[test]
                #[ignore = "touches the Metal device; run only in a dedicated device session"]
                fn a_pipeline_builds_from_the_archive_with_fail_on_miss() {
                    let device = new_device();
                    let dir = ScratchDir::new("archive-hit");
                    let (path, _) = archive_of(&device, &dir, "archived_copy");
                    let hooks = device.artifact_hooks().expect("artifact hooks");
                    let before = device.lock_pipelines().map.len();
                    hooks
                        .create_pipeline_from_archive_path(
                            ARCHIVE_MSL,
                            "archived_copy",
                            MslMathMode::Safe,
                            &path,
                            true,
                        )
                        .expect("create from archive");
                    assert_eq!(device.lock_pipelines().map.len(), before + 1);
                }

                /// archive に無い入口は、`true` なら `ArtifactRejected`（`compute-pipeline`）で表は変わらず、`false` なら作られる。
                #[test]
                #[ignore = "touches the Metal device; run only in a dedicated device session"]
                fn an_entry_missing_from_the_archive_fails_only_with_fail_on_miss() {
                    let device = new_device();
                    let dir = ScratchDir::new("archive-miss");
                    let (path, _) = archive_of(&device, &dir, "archived_copy");
                    let hooks = device.artifact_hooks().expect("artifact hooks");
                    let before = device.lock_pipelines().map.len();
                    assert!(matches!(
                        hooks.create_pipeline_from_archive_path(
                            ARCHIVE_MSL,
                            "unarchived_copy",
                            MslMathMode::Safe,
                            &path,
                            true,
                        ),
                        Err(ContractError::ArtifactRejected {
                            kind: "compute-pipeline",
                            ..
                        })
                    ));
                    assert_eq!(device.lock_pipelines().map.len(), before);
                    hooks
                        .create_pipeline_from_archive_path(
                            ARCHIVE_MSL,
                            "unarchived_copy",
                            MslMathMode::Safe,
                            &path,
                            false,
                        )
                        .expect("create without fail_on_archive_miss");
                    assert_eq!(device.lock_pipelines().map.len(), before + 1);
                }

                /// archive から作ったパイプラインは束縛の無い配置で表に置かれ、束縛 1 つの `dispatch_ex` は拒まれて記録されない。
                #[test]
                #[ignore = "touches the Metal device; run only in a dedicated device session"]
                fn an_archive_pipeline_rejects_a_binding_without_recording() {
                    let device = new_device();
                    let dir = ScratchDir::new("archive-dispatch");
                    let (path, _) = archive_of(&device, &dir, "archived_copy");
                    let hooks = device.artifact_hooks().expect("artifact hooks");
                    let handle = hooks
                        .create_pipeline_from_archive_path(
                            ARCHIVE_MSL,
                            "archived_copy",
                            MslMathMode::Safe,
                            &path,
                            true,
                        )
                        .expect("create from archive");
                    let buf = buffer_of(&device, &[0; 4]);
                    let mut enc = device.create_encoder();
                    let id = enc.__backend_id();
                    let r = device.dispatch_ex(
                        &mut enc,
                        &handle,
                        &[Binding::new(0, &buf, 0)],
                        &[],
                        [1, 1, 1],
                        [1, 1, 1],
                        &[],
                    );
                    match r {
                        Err(ContractError::InvalidArgument(m)) => {
                            assert!(m.contains("is not in the binding layout"), "{m}");
                        }
                        other => panic!("unexpected: {other:?}"),
                    }
                    assert_eq!(record_count(&device, id), Some(0));
                }

                const U32X4: &[u64] = &[4];
                const UNIT: &[i64] = &[1];

                // ART-31・ART-32
                /// 宣言つきで作った archive のパイプラインは、束縛 2 つの `dispatch_ex` を受け付け、出力が入力と同じになる。
                #[test]
                #[ignore = "touches the Metal device; run only in a dedicated device session"]
                fn a_declared_archive_pipeline_accepts_two_bindings_and_copies() {
                    let device = new_device();
                    let dir = ScratchDir::new("declared-archive-copy");
                    let (path, _) = archive_of(&device, &dir, "archived_copy");
                    let hooks = device.artifact_hooks().expect("artifact hooks");
                    let declared = [
                        spec(0, DType::U32, U32X4, UNIT),
                        spec(1, DType::U32, U32X4, UNIT),
                    ];
                    let handle = hooks
                        .create_pipeline_checked_from_archive_path(
                            ARCHIVE_MSL,
                            "archived_copy",
                            MslMathMode::Safe,
                            &path,
                            true,
                            &declared,
                        )
                        .expect("create from archive");
                    let src = buffer_of(&device, &[5, 6, 7, 8]);
                    let dst = zeroed(&device, 4);
                    let mut enc = device.create_encoder();
                    let id = enc.__backend_id();
                    device
                        .dispatch_ex(
                            &mut enc,
                            &handle,
                            &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                            &[],
                            [4, 1, 1],
                            [1, 1, 1],
                            &[],
                        )
                        .expect("dispatch");
                    assert_eq!(record_count(&device, id), Some(1));
                    submit_and_wait(&device, enc);
                    assert_eq!(read_u32s(&device, &dst, 4), vec![5, 6, 7, 8]);
                }

                // ART-31・ART-32
                /// slot が重複する宣言は `InvalidArgument` で拒まれ、表の件数は変わらない。
                #[test]
                #[ignore = "touches the Metal device; run only in a dedicated device session"]
                fn a_declared_archive_pipeline_rejects_duplicate_slots() {
                    let device = new_device();
                    let dir = ScratchDir::new("declared-archive-dup");
                    let (path, _) = archive_of(&device, &dir, "archived_copy");
                    let hooks = device.artifact_hooks().expect("artifact hooks");
                    let before = device.lock_pipelines().map.len();
                    let declared = [
                        spec(0, DType::U32, U32X4, UNIT),
                        spec(0, DType::U32, U32X4, UNIT),
                    ];
                    let r = hooks.create_pipeline_checked_from_archive_path(
                        ARCHIVE_MSL,
                        "archived_copy",
                        MslMathMode::Safe,
                        &path,
                        true,
                        &declared,
                    );
                    assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
                    assert_eq!(device.lock_pipelines().map.len(), before);
                }

                // ART-31・ART-32
                /// shape と stride の次元数が違う宣言は `C3:` で始まる `InvalidArgument` で拒まれ、表の件数は変わらない。
                #[test]
                #[ignore = "touches the Metal device; run only in a dedicated device session"]
                fn a_declared_archive_pipeline_rejects_mismatched_dimensions_by_c3() {
                    let device = new_device();
                    let dir = ScratchDir::new("declared-archive-c3");
                    let (path, _) = archive_of(&device, &dir, "archived_copy");
                    let hooks = device.artifact_hooks().expect("artifact hooks");
                    let before = device.lock_pipelines().map.len();
                    let declared = [spec(0, DType::U32, &[4, 4], UNIT)];
                    let r = hooks.create_pipeline_checked_from_archive_path(
                        ARCHIVE_MSL,
                        "archived_copy",
                        MslMathMode::Safe,
                        &path,
                        true,
                        &declared,
                    );
                    match r {
                        Err(ContractError::InvalidArgument(m)) => {
                            assert!(m.starts_with("C3:"), "{m}")
                        }
                        other => panic!("unexpected: {other:?}"),
                    }
                    assert_eq!(device.lock_pipelines().map.len(), before);
                }

                // ART-31・ART-32
                /// 相対パスは `InvalidArgument` で拒まれ、表の件数は変わらない。
                #[test]
                #[ignore = "touches the Metal device; run only in a dedicated device session"]
                fn a_declared_archive_pipeline_rejects_a_relative_path() {
                    let device = new_device();
                    let hooks = device.artifact_hooks().expect("artifact hooks");
                    let before = device.lock_pipelines().map.len();
                    let declared = [spec(0, DType::U32, U32X4, UNIT)];
                    let r = hooks.create_pipeline_checked_from_archive_path(
                        ARCHIVE_MSL,
                        "archived_copy",
                        MslMathMode::Safe,
                        Path::new("relative.archive"),
                        true,
                        &declared,
                    );
                    assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
                    assert_eq!(device.lock_pipelines().map.len(), before);
                }

                // ART-31・ART-32
                /// archive に無い入口は、`fail_on_archive_miss` が `true` なら `compute-pipeline` で拒まれ、`false` なら作られる。
                #[test]
                #[ignore = "touches the Metal device; run only in a dedicated device session"]
                fn a_declared_archive_entry_missing_fails_only_with_fail_on_miss() {
                    let device = new_device();
                    let dir = ScratchDir::new("declared-archive-miss");
                    let (path, _) = archive_of(&device, &dir, "archived_copy");
                    let hooks = device.artifact_hooks().expect("artifact hooks");
                    let declared = [
                        spec(0, DType::U32, U32X4, UNIT),
                        spec(1, DType::U32, U32X4, UNIT),
                    ];
                    let before = device.lock_pipelines().map.len();
                    let r = hooks.create_pipeline_checked_from_archive_path(
                        ARCHIVE_MSL,
                        "unarchived_copy",
                        MslMathMode::Safe,
                        &path,
                        true,
                        &declared,
                    );
                    assert!(
                        matches!(
                            r,
                            Err(ContractError::ArtifactRejected {
                                kind: "compute-pipeline",
                                ..
                            })
                        ),
                        "{r:?}"
                    );
                    assert_eq!(device.lock_pipelines().map.len(), before);
                    hooks
                        .create_pipeline_checked_from_archive_path(
                            ARCHIVE_MSL,
                            "unarchived_copy",
                            MslMathMode::Safe,
                            &path,
                            false,
                            &declared,
                        )
                        .expect("create without fail_on_archive_miss");
                    assert_eq!(device.lock_pipelines().map.len(), before + 1);
                }

                /// device の要る比較試験が共有する補助関数（f32 の置き読み・T1 での突き合わせ）。
                #[cfg(feature = "test-support")]
                mod parity_common {
                    use super::*;
                    use fandhe_silicon_core::parity::special_values::compare_f32_with_special_values;
                    use fandhe_silicon_core::parity::tolerance::T1;

                    pub(super) fn u32_of(v: usize) -> u32 {
                        u32::try_from(v).expect("fits in u32")
                    }

                    /// ビット列を保ったまま f32 の列を置く。
                    pub(super) fn f32_buffer(device: &MetalDevice, values: &[f32]) -> BufferHandle {
                        let bits: Vec<u32> = values.iter().map(|v| v.to_bits()).collect();
                        buffer_of(device, &bits)
                    }

                    pub(super) fn read_f32s(
                        device: &MetalDevice,
                        h: &BufferHandle,
                        len: usize,
                    ) -> Vec<f32> {
                        read_u32s(device, h, len as u64)
                            .into_iter()
                            .map(f32::from_bits)
                            .collect()
                    }

                    /// 参照と実測を T1 で比べ、外れた要素が 0 でなければケースの名前と最初の位置を添えて落とす。
                    pub(super) fn assert_matches_reference(
                        name: &str,
                        reference: &[f32],
                        actual: &[f32],
                    ) {
                        let cmp = compare_f32_with_special_values(reference, actual, T1)
                            .expect("compare");
                        if !cmp.is_match() {
                            let at = cmp.first_mismatch();
                            let pair = at.map(|i| (reference.get(i), actual.get(i)));
                            panic!("{name}: mismatch at {at:?}: (reference, actual) = {pair:?}");
                        }
                    }
                }

                /// metallib から作った GEMM と ReLU を `dispatch_checked` で投入し、CPU の参照と比べる device の試験。
                #[cfg(feature = "test-support")]
                mod parity_gemm_relu {
                    use super::parity_common::{
                        assert_matches_reference, f32_buffer, read_f32s, u32_of,
                    };
                    use super::*;
                    use fandhe_silicon_core::parity::case_inputs::{CaseId, CaseInput};

                    /// ART-17 のポインタ。metallib から作った GEMM を G-01〜G-13・E-1 の 14 件で投入し、CPU の参照と外れた要素 0 で一致する。
                    #[test]
                    #[ignore = "touches the Metal device; run only in a dedicated device session"]
                    fn gemm_from_the_metallib_matches_the_cpu_reference_for_14_cases() {
                        let device = new_device();
                        let dir = ScratchDir::new("parity-gemm");
                        let lib = build_metallib(&dir, "gemm", GEMM_MSL);
                        let ids = [
                            CaseId::G01,
                            CaseId::G02,
                            CaseId::G03,
                            CaseId::G04,
                            CaseId::G05,
                            CaseId::G06,
                            CaseId::G07,
                            CaseId::G08,
                            CaseId::G09,
                            CaseId::G10,
                            CaseId::G11,
                            CaseId::G12,
                            CaseId::G13,
                            CaseId::E1,
                        ];
                        for id in ids {
                            let CaseInput::Gemm(g) = id.input().expect("input") else {
                                panic!("{}: not a gemm input", id.name());
                            };
                            let output = id.reference().expect("reference");
                            let reference = output.as_f32().expect("f32 reference");
                            let (m, k, n) = (g.m(), g.k(), g.n());
                            let (sa, sb, sc) = (
                                [m as u64, k as u64],
                                [k as u64, n as u64],
                                [m as u64, n as u64],
                            );
                            let (ra, rb, rc) = ([k as i64, 1], [n as i64, 1], [n as i64, 1]);
                            let declared = [
                                spec(0, DType::F32, &sa, &ra),
                                spec(1, DType::F32, &sb, &rb),
                                spec(2, DType::F32, &sc, &rc),
                                spec(3, DType::U32, &[3], &[1]),
                            ];
                            let hooks = device.artifact_hooks().expect("artifact hooks");
                            let p = hooks
                                .create_pipeline_checked_from_metallib(&lib, "gemm_f32", &declared)
                                .expect("create from metallib");
                            let a = f32_buffer(&device, g.a());
                            let b = f32_buffer(&device, g.b());
                            let c = zeroed(&device, (m * n) as u64);
                            let dims = to_bytes(&[u32_of(m), u32_of(k), u32_of(n)]);
                            let mut enc = device.create_encoder();
                            let enc_id = enc.__backend_id();
                            let r = device.dispatch_checked(
                                &mut enc,
                                &p,
                                &[
                                    Binding::new(0, &a, 0),
                                    Binding::new(1, &b, 0),
                                    Binding::new(2, &c, 0),
                                ],
                                &[ConstantBinding::new(3, &dims)],
                                &declared,
                                [u32_of(n.div_ceil(8)), u32_of(m.div_ceil(8)), 1],
                                [8, 8, 1],
                                &[],
                            );
                            assert_eq!(r, Ok(()), "{}", id.name());
                            assert_eq!(record_count(&device, enc_id), Some(1), "{}", id.name());
                            submit_and_wait(&device, enc);
                            let actual = read_f32s(&device, &c, m * n);
                            assert_matches_reference(id.name(), reference, &actual);
                        }
                    }

                    /// ART-17 のポインタ。metallib から作った ReLU を E-2 で投入し、CPU の参照と外れた要素 0 で一致する。
                    #[test]
                    #[ignore = "touches the Metal device; run only in a dedicated device session"]
                    fn relu_from_the_metallib_matches_the_cpu_reference() {
                        let device = new_device();
                        let dir = ScratchDir::new("parity-relu");
                        let lib = build_metallib(&dir, "relu", RELU_MSL);
                        let id = CaseId::E2;
                        let CaseInput::Relu(x) = id.input().expect("input") else {
                            panic!("{}: not a relu input", id.name());
                        };
                        let output = id.reference().expect("reference");
                        let reference = output.as_f32().expect("f32 reference");
                        let len = x.len();
                        let shape = [len as u64];
                        let declared = [
                            spec(0, DType::F32, &shape, &[1]),
                            spec(1, DType::F32, &shape, &[1]),
                            spec(2, DType::U32, &[1], &[1]),
                        ];
                        let hooks = device.artifact_hooks().expect("artifact hooks");
                        let p = hooks
                            .create_pipeline_checked_from_metallib(&lib, "relu_f32", &declared)
                            .expect("create from metallib");
                        let xb = f32_buffer(&device, &x);
                        let yb = zeroed(&device, len as u64);
                        let consts = to_bytes(&[u32_of(len)]);
                        let mut enc = device.create_encoder();
                        let enc_id = enc.__backend_id();
                        let r = device.dispatch_checked(
                            &mut enc,
                            &p,
                            &[Binding::new(0, &xb, 0), Binding::new(1, &yb, 0)],
                            &[ConstantBinding::new(2, &consts)],
                            &declared,
                            [u32_of(len.div_ceil(64)), 1, 1],
                            [64, 1, 1],
                            &[],
                        );
                        assert_eq!(r, Ok(()), "{}", id.name());
                        assert_eq!(record_count(&device, enc_id), Some(1), "{}", id.name());
                        submit_and_wait(&device, enc);
                        let actual = read_f32s(&device, &yb, len);
                        assert_matches_reference(id.name(), reference, &actual);
                    }
                }

                /// metallib から作った部分 Top-k を `dispatch_checked` で投入し、CPU の参照と比べる device の試験。
                #[cfg(feature = "test-support")]
                mod parity_topk {
                    use super::parity_common::{f32_buffer, u32_of};
                    use super::*;
                    use fandhe_silicon_core::parity::case_inputs::{CaseId, CaseInput};
                    use fandhe_silicon_core::parity::topk::{TopKEntry, compare_topk};

                    /// ART-17 のポインタ。metallib から作った部分 Top-k を E-3・E-4 で投入し、CPU の参照と外れた件数 0 で一致する。
                    #[test]
                    #[ignore = "touches the Metal device; run only in a dedicated device session"]
                    fn topk_from_the_metallib_matches_the_cpu_reference_for_2_cases() {
                        let device = new_device();
                        let dir = ScratchDir::new("parity-topk");
                        let lib = build_metallib(&dir, "topk", TOPK_MSL);
                        for id in [CaseId::E3, CaseId::E4] {
                            let CaseInput::TopK { scores, k } = id.input().expect("input") else {
                                panic!("{}: not a top-k input", id.name());
                            };
                            let output = id.reference().expect("reference");
                            let reference = output.as_topk().expect("top-k reference");
                            let len = scores.len();
                            let (s_len, s_k) = ([len as u64], [k as u64]);
                            let declared = [
                                spec(0, DType::F32, &s_len, &[1]),
                                spec(1, DType::U32, &s_k, &[1]),
                                spec(2, DType::F32, &s_k, &[1]),
                                spec(3, DType::U32, &[1], &[1]),
                                spec(4, DType::U32, &[2], &[1]),
                            ];
                            let hooks = device.artifact_hooks().expect("artifact hooks");
                            let p = hooks
                                .create_pipeline_checked_from_metallib(&lib, "topk_f32", &declared)
                                .expect("create from metallib");
                            let sb = f32_buffer(&device, &scores);
                            let slots = zeroed(&device, k as u64);
                            let outs = zeroed(&device, k as u64);
                            let count = zeroed(&device, 1);
                            let params = to_bytes(&[u32_of(len), u32_of(k)]);
                            let mut enc = device.create_encoder();
                            let enc_id = enc.__backend_id();
                            let r = device.dispatch_checked(
                                &mut enc,
                                &p,
                                &[
                                    Binding::new(0, &sb, 0),
                                    Binding::new(1, &slots, 0),
                                    Binding::new(2, &outs, 0),
                                    Binding::new(3, &count, 0),
                                ],
                                &[ConstantBinding::new(4, &params)],
                                &declared,
                                [1, 1, 1],
                                [1, 1, 1],
                                &[],
                            );
                            assert_eq!(r, Ok(()), "{}", id.name());
                            assert_eq!(record_count(&device, enc_id), Some(1), "{}", id.name());
                            submit_and_wait(&device, enc);
                            let n = read_u32s(&device, &count, 1)
                                .first()
                                .copied()
                                .and_then(|c| usize::try_from(c).ok())
                                .expect("count");
                            assert_eq!(n, reference.len(), "{}", id.name());
                            let actual: Vec<TopKEntry> = read_u32s(&device, &slots, k as u64)
                                .into_iter()
                                .zip(read_u32s(&device, &outs, k as u64))
                                .take(n)
                                .map(|(slot, bits)| TopKEntry::new(slot, f32::from_bits(bits)))
                                .collect();
                            let cmp = compare_topk(reference, &actual).expect("compare");
                            if !cmp.is_match() {
                                let at = cmp.first_mismatch();
                                panic!(
                                    "{}: mismatch at {at:?}: reference {:?}, actual {:?}",
                                    id.name(),
                                    at.and_then(|i| reference.get(i)),
                                    at.and_then(|i| actual.get(i)),
                                );
                            }
                        }
                    }
                }

                /// metallib から作った simdgroup 行列の GEMM を `dispatch_checked` で投入し、CPU の参照と比べる device の試験。
                #[cfg(feature = "test-support")]
                mod parity_coopmat {
                    use super::parity_common::{
                        assert_matches_reference, f32_buffer, read_f32s, u32_of,
                    };
                    use super::*;
                    use fandhe_silicon_core::parity::binary16::widen_binary16_slice;
                    use fandhe_silicon_core::parity::case_inputs::{OutputClass, classify};
                    use fandhe_silicon_core::parity::cpu_reference::reference_gemm_f32;
                    use fandhe_silicon_core::parity::gemm_inputs::{
                        GemmGateRow, GemmInputDtype, generate_f32, reference_for,
                    };

                    /// 8×8 のタイルを 1 つの simdgroup が受け持ち、`k` を 8 ずつ進めて積和する MSL（TASK-492）。形は 8 の倍数に限る。
                    const COOPMAT_GEMM_MSL: &str = "#include <metal_stdlib>\n\
                                        #include <metal_simdgroup_matrix>\n\
                                        using namespace metal;\n\
                                        struct Dims { uint m; uint k; uint n; };\n\
                                        kernel void coopmat_gemm_f32(device const float* a [[buffer(0)]],\n\
                                                                    device const float* b [[buffer(1)]],\n\
                                                                    device float* c [[buffer(2)]],\n\
                                                                    constant Dims& dims [[buffer(3)]],\n\
                                                                    uint2 tile [[threadgroup_position_in_grid]]) {\n\
                                            uint row = tile.y * 8;\n\
                                            uint col = tile.x * 8;\n\
                                            simdgroup_float8x8 acc = make_filled_simdgroup_matrix<float, 8, 8>(0.0f);\n\
                                            for (uint i = 0; i < dims.k; i += 8) {\n\
                                                simdgroup_float8x8 ma;\n\
                                                simdgroup_float8x8 mb;\n\
                                                simdgroup_load(ma, a + row * dims.k + i, dims.k);\n\
                                                simdgroup_load(mb, b + i * dims.n + col, dims.n);\n\
                                                simdgroup_multiply_accumulate(acc, ma, mb, acc);\n\
                                            }\n\
                                            simdgroup_store(acc, c + row * dims.n + col, dims.n);\n\
                                        }\n";

                    /// 実機の最大のバッファの長さを上限にした device。大きな行の入力を置くのに使う。
                    fn device_with_real_limit() -> MetalDevice {
                        let device = MTLCreateSystemDefaultDevice().expect("default device");
                        let max = u64::try_from(device.maxBufferLength()).expect("fits in u64");
                        let queue = device.newCommandQueue().expect("queue");
                        MetalDevice::new(
                            __backend_next_device_id().expect("id"),
                            take_next(&NEXT_GENERATION).expect("generation"),
                            String::new(),
                            LimitsTable {
                                max_buffer_bytes: max,
                                max_dispatch_dims: [u32::MAX; 3],
                                max_texture_size: MAX_TEXTURE_SIZE,
                            },
                            device,
                            queue,
                        )
                    }

                    /// 120 秒まで `poll` を繰り返し、`Complete` になることを確かめる。
                    fn wait_long(device: &MetalDevice, token: SubmitToken) {
                        let started = std::time::Instant::now();
                        loop {
                            match device.poll(token) {
                                CompletionState::Pending => {}
                                state => {
                                    assert_eq!(state, CompletionState::Complete);
                                    return;
                                }
                            }
                            assert!(
                                started.elapsed() < std::time::Duration::from_secs(120),
                                "submission did not complete"
                            );
                            std::thread::sleep(std::time::Duration::from_millis(1));
                        }
                    }

                    /// 8 の倍数へ切り上げる。
                    fn pad8(x: usize) -> usize {
                        x.div_ceil(8).checked_mul(8).expect("no overflow")
                    }

                    /// 行優先の行列を、右と下を 0 で埋めた `rows_p`×`cols_p` へ写す。
                    fn pad_matrix(
                        values: &[f32],
                        rows: usize,
                        cols: usize,
                        rows_p: usize,
                        cols_p: usize,
                    ) -> Vec<f32> {
                        assert_eq!(values.len(), rows * cols);
                        let mut out = vec![0.0f32; rows_p * cols_p];
                        for (dst, src) in
                            out.chunks_exact_mut(cols_p).zip(values.chunks_exact(cols))
                        {
                            dst.get_mut(..cols)
                                .expect("row has room")
                                .copy_from_slice(src);
                        }
                        out
                    }

                    /// 詰めた行列から先頭の `rows`×`cols` を行優先で取り出す。
                    fn unpad_matrix(
                        c: &[f32],
                        rows: usize,
                        cols: usize,
                        cols_p: usize,
                    ) -> Vec<f32> {
                        c.chunks_exact(cols_p)
                            .take(rows)
                            .flat_map(|row| row.get(..cols).expect("row has cols").iter().copied())
                            .collect()
                    }

                    /// 1 つの入力を投入し、`reference` と比べる。
                    fn run_input(
                        device: &MetalDevice,
                        lib: &Path,
                        row: GemmGateRow,
                        label: &str,
                        a: &[f32],
                        b: &[f32],
                        reference: &[f32],
                    ) {
                        let (m, k, n) = (row.m(), row.k(), row.n());
                        let (mp, kp, np) = (pad8(m), pad8(k), pad8(n));
                        let (sa, sb, sc) = (
                            [mp as u64, kp as u64],
                            [kp as u64, np as u64],
                            [mp as u64, np as u64],
                        );
                        let (ra, rb, rc) = ([kp as i64, 1], [np as i64, 1], [np as i64, 1]);
                        let declared = [
                            spec(0, DType::F32, &sa, &ra),
                            spec(1, DType::F32, &sb, &rb),
                            spec(2, DType::F32, &sc, &rc),
                            spec(3, DType::U32, &[3], &[1]),
                        ];
                        let hooks = device.artifact_hooks().expect("artifact hooks");
                        let p = hooks
                            .create_pipeline_checked_from_metallib(
                                lib,
                                "coopmat_gemm_f32",
                                &declared,
                            )
                            .expect("create from metallib");
                        let ab = f32_buffer(device, &pad_matrix(a, m, k, mp, kp));
                        let bb = f32_buffer(device, &pad_matrix(b, k, n, kp, np));
                        let cb = zeroed(device, (mp * np) as u64);
                        let dims = to_bytes(&[u32_of(mp), u32_of(kp), u32_of(np)]);
                        let name = format!("{}/{label}", row.name());
                        let mut enc = device.create_encoder();
                        let enc_id = enc.__backend_id();
                        let r = device.dispatch_checked(
                            &mut enc,
                            &p,
                            &[
                                Binding::new(0, &ab, 0),
                                Binding::new(1, &bb, 0),
                                Binding::new(2, &cb, 0),
                            ],
                            &[ConstantBinding::new(3, &dims)],
                            &declared,
                            [u32_of(np / 8), u32_of(mp / 8), 1],
                            [32, 1, 1],
                            &[],
                        );
                        assert_eq!(r, Ok(()), "{name}");
                        assert_eq!(record_count(device, enc_id), Some(1), "{name}");
                        let token = device.submit(enc, &[]).expect("submit");
                        wait_long(device, token);
                        let actual = unpad_matrix(&read_f32s(device, &cb, mp * np), m, n, np);
                        assert_matches_reference(&name, reference, &actual);
                    }

                    /// 1 つの行について、1 つ目の入力と特殊値を置いた入力を投入して比べる。
                    fn run_row(row: GemmGateRow) {
                        assert!(COOPMAT_GEMM_MSL.contains("simdgroup_multiply_accumulate"));
                        let device = device_with_real_limit();
                        let dir = ScratchDir::new("parity-coopmat");
                        let lib = build_metallib(&dir, "coopmat", COOPMAT_GEMM_MSL);
                        let (m, k, n) = (row.m(), row.k(), row.n());

                        let inputs = generate_f32(row).expect("inputs");
                        let half = inputs.to_binary16().expect("binary16 inputs");
                        let a = widen_binary16_slice(half.a()).expect("widen a");
                        let b = widen_binary16_slice(half.b()).expect("widen b");
                        let reference =
                            reference_for(row, GemmInputDtype::F16Acc, &inputs).expect("reference");
                        run_input(&device, &lib, row, "first", &a, &b, reference.values());

                        let mut a2 = a.clone();
                        let specials = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -0.0];
                        for (r, v) in specials.into_iter().enumerate() {
                            *a2.get_mut(r * k).expect("row has a first column") = v;
                        }
                        let reference2 = reference_gemm_f32(&a2, &b, m, k, n).expect("reference");
                        for class in [OutputClass::Nan, OutputClass::PosInf, OutputClass::NegInf] {
                            assert!(
                                reference2.iter().any(|&x| classify(x) == class),
                                "{}: no {class:?} in the reference",
                                row.name()
                            );
                        }
                        run_input(&device, &lib, row, "special", &a2, &b, &reference2);
                    }

                    /// ART-17 のポインタ。metallib から作った simdgroup 行列の GEMM を sq512 の 2 つの入力で投入し、CPU の参照と外れた要素 0 で一致する。
                    #[test]
                    #[ignore = "touches the Metal device; run only in a dedicated device session"]
                    fn coopmat_gemm_from_the_metallib_matches_the_cpu_reference_for_sq512() {
                        run_row(GemmGateRow::Sq512);
                    }

                    /// ART-17 のポインタ。metallib から作った simdgroup 行列の GEMM を sq2048 の 2 つの入力で投入し、CPU の参照と外れた要素 0 で一致する。
                    #[test]
                    #[ignore = "touches the Metal device; run only in a dedicated device session"]
                    fn coopmat_gemm_from_the_metallib_matches_the_cpu_reference_for_sq2048() {
                        run_row(GemmGateRow::Sq2048);
                    }

                    /// ART-17 のポインタ。metallib から作った simdgroup 行列の GEMM を sq4096 の 2 つの入力で投入し、CPU の参照と外れた要素 0 で一致する。
                    #[test]
                    #[ignore = "touches the Metal device; run only in a dedicated device session"]
                    fn coopmat_gemm_from_the_metallib_matches_the_cpu_reference_for_sq4096() {
                        run_row(GemmGateRow::Sq4096);
                    }

                    /// ART-17 のポインタ。metallib から作った simdgroup 行列の GEMM を rect4096x1024x4096 の 2 つの入力で投入し、CPU の参照と外れた要素 0 で一致する。
                    #[test]
                    #[ignore = "touches the Metal device; run only in a dedicated device session"]
                    fn coopmat_gemm_from_the_metallib_matches_the_cpu_for_rect4096x1024x4096() {
                        run_row(GemmGateRow::Rect4096x1024x4096);
                    }

                    /// ART-17 のポインタ。metallib から作った simdgroup 行列の GEMM を odd37x41x53 の 2 つの入力で投入し、CPU の参照と外れた要素 0 で一致する。
                    #[test]
                    #[ignore = "touches the Metal device; run only in a dedicated device session"]
                    fn coopmat_gemm_from_the_metallib_matches_the_cpu_reference_for_odd37x41x53() {
                        run_row(GemmGateRow::Odd37x41x53);
                    }
                }
            }
        }

        /// DEV-80・TASK-2932 のポインタ。`fault_hooks` の口から模擬のロストを呼ぶ。
        #[cfg(feature = "fault-injection")]
        mod lost {
            use super::*;
            use fandhe_silicon_core::fault::{HookFault, inject};

            fn seen_by(device: &MetalDevice) -> Arc<Mutex<Vec<DeviceLostReason>>> {
                let seen = Arc::new(Mutex::new(Vec::new()));
                let sink = Arc::clone(&seen);
                DeviceLostNotify::set_lost_callback(
                    device,
                    Box::new(move |reason| sink.lock().unwrap().push(reason)),
                );
                seen
            }

            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn the_hooks_are_present_and_only_the_loss_is_overridden() {
                let device = new_device();
                assert!(device.fault_hooks().is_some());
                assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
                assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
                for fault in [
                    HookFault::RuntimeError("x".into()),
                    HookFault::ValidationReport("x".into()),
                ] {
                    let r = inject(device.fault_hooks(), fault);
                    assert!(
                        matches!(r, Err(ContractError::UnsupportedExtensionDefault { .. })),
                        "{r:?}"
                    );
                }
            }

            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn a_pending_completion_callback_gets_lost_once_after_the_loss() {
                let device = new_device();
                // 確定を遅らせて、未完了の投入を決定的に作る。
                device.hold_commits();
                let token = device.submit(device.create_encoder(), &[]).expect("submit");
                assert_eq!(device.poll(token), CompletionState::Pending);
                let seen = Arc::new(Mutex::new(Vec::new()));
                let sink = Arc::clone(&seen);
                device.on_complete(
                    token,
                    Box::new(move |state| sink.lock().unwrap().push(state)),
                );

                inject(
                    device.fault_hooks(),
                    HookFault::DeviceLost(DeviceLostReason::Unknown),
                )
                .expect("loss");
                assert_eq!(*seen.lock().unwrap(), [CompletionState::Lost]);
                assert_eq!(device.poll(token), CompletionState::Lost);

                // 確定して完了させ、駆動を重ねても `Complete` は届かず、二重にも呼ばれない。
                for buffer in device.release_held_commits() {
                    buffer.waitUntilCompleted();
                }
                device.drive_callbacks(device.current_generation());
                assert_eq!(*seen.lock().unwrap(), [CompletionState::Lost]);
            }

            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn a_handle_from_before_the_loss_can_still_be_freed_once() {
                let device = new_device();
                let handle = device
                    .allocate(
                        64,
                        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
                    )
                    .expect("allocate");
                inject(
                    device.fault_hooks(),
                    HookFault::DeviceLost(DeviceLostReason::Unknown),
                )
                .expect("loss");
                // ロストの後も、`free` 以外はロスト前のハンドルを拒む。
                assert!(device.upload(&handle, 0, &[1]).is_err());
                assert_eq!(device.lock_buffers().map.len(), 1);

                let again = BufferHandle::__backend_new(
                    handle.__backend_generation(),
                    handle.__backend_id(),
                    handle.__backend_device_id(),
                    64,
                    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
                );
                device.free(handle);
                assert_eq!(device.lock_buffers().map.len(), 0);
                assert_eq!(device.lock_buffers().pool.entries, 1);
                // 外れた後の `free` は何も起きない。
                device.free(again);
                assert_eq!(device.lock_buffers().pool.entries, 1);
            }

            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn each_reason_reaches_the_callback_once_and_the_generation_moves_once() {
                for reason in [
                    DeviceLostReason::Destroyed,
                    DeviceLostReason::Unknown,
                    DeviceLostReason::ValidationError("v".into()),
                ] {
                    let device = new_device();
                    let seen = seen_by(&device);
                    let before = device.generation();

                    inject(device.fault_hooks(), HookFault::DeviceLost(reason.clone()))
                        .expect("first loss");
                    let after = device.generation();
                    assert!(after > before, "{before} -> {after}");
                    assert_eq!(*seen.lock().unwrap(), [reason]);

                    inject(
                        device.fault_hooks(),
                        HookFault::DeviceLost(DeviceLostReason::Unknown),
                    )
                    .expect("second loss");
                    assert_eq!(device.generation(), after);
                    assert_eq!(seen.lock().unwrap().len(), 1);
                }
            }
        }

        /// この device の上で `pipeline_cache_key` の版の欄に入るはずの値。
        fn device_key_version(device: &MetalDevice) -> u64 {
            let os_version = NSProcessInfo::processInfo()
                .operatingSystemVersionString()
                .to_string();
            cache_key_version(&os_version, &device.device.name().to_string())
        }

        /// `MslWithOptions`（`Safe`）を同じ入力で 2 回呼ぶと、同じ `Some` のキーになる（ART-37 のポインタ）。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn pipeline_cache_key_of_safe_msl_with_options_is_stable() {
            let device = new_device();
            let input = PipelineInput::MslWithOptions {
                source: KERNEL,
                entry_point: "k",
                math_mode: MslMathMode::Safe,
            };
            let a = device.pipeline_cache_key(&input, true).expect("a");
            let b = device.pipeline_cache_key(&input, true).expect("b");
            assert_eq!(a, b);
            assert_eq!(a.compiler_version, device_key_version(&device));
            assert_eq!(a.driver_version, Some(a.compiler_version));
            assert!(device.lock_pipelines().map.is_empty());
        }

        /// 数学モード・ソース・`bounds_checked` を 1 つだけ変えると、対応する欄だけが変わる（ART-38 のポインタ）。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn pipeline_cache_key_changes_only_the_changed_field() {
            const OTHER: &str = "kernel void k(device float* out [[buffer(0)]]) { out[0] = 2.0; }";
            let device = new_device();
            let input = |source, math_mode| PipelineInput::MslWithOptions {
                source,
                entry_point: "k",
                math_mode,
            };
            let base = device
                .pipeline_cache_key(&input(KERNEL, MslMathMode::Safe), false)
                .expect("base");
            let fast = device
                .pipeline_cache_key(&input(KERNEL, MslMathMode::Fast), false)
                .expect("fast");
            assert_ne!(base.options_hash, fast.options_hash);
            assert_eq!(
                CacheKey {
                    options_hash: base.options_hash,
                    ..fast
                },
                base
            );
            let other = device
                .pipeline_cache_key(&input(OTHER, MslMathMode::Safe), false)
                .expect("other");
            assert_ne!(base.source_hash, other.source_hash);
            assert_eq!(
                CacheKey {
                    source_hash: base.source_hash,
                    ..other
                },
                base
            );
            let checked = device
                .pipeline_cache_key(&input(KERNEL, MslMathMode::Safe), true)
                .expect("checked");
            assert_eq!(
                CacheKey {
                    bounds_checked: false,
                    ..checked
                },
                base
            );
        }

        /// 4 つの MSL の入力のキーが、組み立ての関数とこの device の版の値から決まる値と同じで、
        /// MSL でない入力は `None`（TASK-501 のポインタ）。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn pipeline_cache_key_of_each_msl_input_matches_the_pure_key() {
            let device = new_device();
            let version = device_key_version(&device);
            let constants = [FunctionConstant {
                index: 0,
                value: FunctionConstantValue::U32(4),
            }];
            let inputs = [
                msl("k"),
                PipelineInput::MslSpecialized {
                    source: KERNEL,
                    entry_point: "k",
                    function_constants: &constants,
                },
                PipelineInput::MslWithOptions {
                    source: KERNEL,
                    entry_point: "k",
                    math_mode: MslMathMode::Fast,
                },
                PipelineInput::MslSpecializedWithOptions {
                    source: KERNEL,
                    entry_point: "k",
                    function_constants: &constants,
                    math_mode: MslMathMode::Safe,
                    float_functions: MslFloatFunctions::Precise,
                },
            ];
            for input in &inputs {
                for bounds_checked in [false, true] {
                    assert_eq!(
                        device.pipeline_cache_key(input, bounds_checked),
                        metal_cache_key(input, bounds_checked, version),
                        "{input:?}"
                    );
                }
            }
            let wgsl = PipelineInput::Wgsl {
                source: "",
                entry_point: "k",
            };
            assert!(device.pipeline_cache_key(&wgsl, false).is_none());
            assert!(device.lock_pipelines().map.is_empty());
        }
    }

    /// 描画先のテクスチャの形を読み出した値。`target_shape` が返し、device の要る試験だけが使う（TASK-377）。
    #[cfg(all(test, feature = "graphics"))]
    #[derive(Debug, PartialEq)]
    struct TargetShape {
        width: usize,
        height: usize,
        pixel_format: MTLPixelFormat,
        storage_mode: MTLStorageMode,
        usage: MTLTextureUsage,
        texture_type: MTLTextureType,
        mipmap_level_count: usize,
        sample_count: usize,
    }

    #[cfg(all(test, feature = "graphics"))]
    impl MetalDevice {
        /// handle の識別子で表を引き、テクスチャの形を読み出す。表に無ければ `None`。錠は引く間だけ取る。
        fn target_shape(&self, target: &RenderTargetHandle) -> Option<TargetShape> {
            use objc2_metal::MTLResource;
            let table = self.lock_targets();
            let entry = table.map.get(&target.__backend_id())?;
            let texture = &entry.texture;
            debug_assert_eq!(usize::try_from(entry.width), Ok(texture.width()));
            debug_assert_eq!(usize::try_from(entry.height), Ok(texture.height()));
            debug_assert_eq!(
                entry.depth.is_some(),
                !texture.usage().contains(MTLTextureUsage::ShaderRead)
            );
            Some(TargetShape {
                width: texture.width(),
                height: texture.height(),
                pixel_format: texture.pixelFormat(),
                storage_mode: texture.storageMode(),
                usage: texture.usage(),
                texture_type: texture.textureType(),
                mipmap_level_count: texture.mipmapLevelCount(),
                sample_count: texture.sampleCount(),
            })
        }
    }

    /// 描画の記録先の描画パスを読み出した値。`recorded_encoder` が返し、device の要る試験だけが使う（TASK-843）。
    #[cfg(all(test, feature = "graphics"))]
    #[derive(Debug, PartialEq)]
    struct RecordedShape {
        width: usize,
        height: usize,
        pixel_format: MTLPixelFormat,
        clear_color: [f64; 4],
        load_action: MTLLoadAction,
        store_action: MTLStoreAction,
        depth: Option<RecordedDepth>,
    }

    /// `RecordedShape` の深度の添え物の部分。
    #[cfg(all(test, feature = "graphics"))]
    #[derive(Debug, PartialEq)]
    struct RecordedDepth {
        pixel_format: MTLPixelFormat,
        clear_depth: f64,
        load_action: MTLLoadAction,
        store_action: MTLStoreAction,
    }

    #[cfg(all(test, feature = "graphics"))]
    impl MetalDevice {
        /// 記録先の識別子で表を引き、描画パスの設定を読み出す。拒否の値を持つ記録先・別の device・表に無い記録先は `None`。
        fn recorded_encoder(&self, encoder: &RenderEncoder) -> Option<RecordedShape> {
            if encoder.__backend_rejected().is_some() || encoder.__backend_device_id() != self.id {
                return None;
            }
            let table = self.lock_render_encoders();
            let recording = table.map.get(&encoder.__backend_id())?;
            let color = color_attachment_zero(&recording.descriptor);
            let texture = color.texture()?;
            let clear = color.clearColor();
            let depth = recording.descriptor.depthAttachment();
            let depth = depth.texture().map(|texture| RecordedDepth {
                pixel_format: texture.pixelFormat(),
                clear_depth: depth.clearDepth(),
                load_action: depth.loadAction(),
                store_action: depth.storeAction(),
            });
            Some(RecordedShape {
                width: texture.width(),
                height: texture.height(),
                pixel_format: texture.pixelFormat(),
                clear_color: [clear.red, clear.green, clear.blue, clear.alpha],
                load_action: color.loadAction(),
                store_action: color.storeAction(),
                depth,
            })
        }
    }

    /// 描画の記録先の作成の 2 つの口が Metal の device の上で作る描画パスの設定と、拒否の値を確かめる、device に触る試験専用の module
    /// （TASK-843 のポインタ）。
    #[cfg(all(test, feature = "graphics"))]
    mod render_encoder_device_tests {
        use super::*;
        use fandhe_silicon_core::graphics::{
            CompareFunction, DepthConfig, DepthFormat, GraphicsOps, PixelFormat,
        };

        /// `Graphics` の device を具体型で作る。具体型の表を読むため、`request_with` を通さず同じ手順で作る。
        fn new_graphics_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            let mut created = MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            );
            created.graphics_enabled = true;
            created
        }

        fn depth_config(clear_value: f32, compare: CompareFunction, write: bool) -> DepthConfig {
            DepthConfig {
                format: DepthFormat::Depth32Float,
                clear_value,
                compare,
                write_enabled: write,
            }
        }

        fn depth_pair(device: &MetalDevice, size: u32) -> (RenderTargetHandle, RenderTargetHandle) {
            device
                .create_offscreen_target_with_depth(
                    size,
                    size,
                    PixelFormat::Rgba8Unorm,
                    depth_config(1.0, CompareFunction::Less, true),
                )
                .expect("create color and depth targets")
        }

        /// (記録先の表の件数, 次に払い出す識別子, 描画先の表の件数)。
        fn state(device: &MetalDevice) -> (usize, u64, usize) {
            let encoders = device.lock_render_encoders();
            let targets = device.lock_targets();
            (encoders.map.len(), encoders.next_id, targets.map.len())
        }

        /// 拒否の値が `InvalidArgument` で操作の名前を含み、識別子が 0 で、表を読み出せず、表の状態が前と同じ。
        fn assert_invalid(
            device: &MetalDevice,
            before: (usize, u64, usize),
            encoder: &RenderEncoder,
            op: &str,
        ) {
            let error = encoder.__backend_rejected().expect("rejected");
            assert!(
                matches!(error, ContractError::InvalidArgument(_)),
                "{error:?}"
            );
            assert!(format!("{error:?}").contains(op), "{op}: {error:?}");
            assert_eq!(encoder.__backend_id(), 0);
            assert!(device.recorded_encoder(encoder).is_none());
            assert_eq!(state(device), before);
        }

        // REND-12
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn create_render_encoder_has_the_fixed_clear_color() {
            let device = new_graphics_device();
            let target = device
                .create_offscreen_target(512, 512, PixelFormat::Rgba8Unorm)
                .expect("create color target");
            let encoder = device.create_render_encoder(&target);
            assert!(encoder.__backend_rejected().is_none());
            assert_eq!(encoder.__backend_id(), 1);
            assert_eq!(
                device.recorded_encoder(&encoder),
                Some(RecordedShape {
                    width: 512,
                    height: 512,
                    pixel_format: MTLPixelFormat::RGBA8Unorm,
                    clear_color: clear_color_f64(DEFAULT_CLEAR_COLOR),
                    load_action: MTLLoadAction::Clear,
                    store_action: MTLStoreAction::Store,
                    depth: None,
                })
            );
        }

        // REND-14
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn create_render_encoder_with_depth_passes_the_clear_color_and_depth_value() {
            let device = new_graphics_device();
            let clear_color = [0.25, 0.5, 0.75, 1.0];
            for clear_value in [0.5_f32, 0.25] {
                for compare in [
                    CompareFunction::Less,
                    CompareFunction::LessEqual,
                    CompareFunction::Always,
                ] {
                    for write in [true, false] {
                        let (color, depth) = device
                            .create_offscreen_target_with_depth(
                                64,
                                64,
                                PixelFormat::Rgba8Unorm,
                                depth_config(clear_value, compare, write),
                            )
                            .expect("create color and depth targets");
                        let encoder =
                            device.create_render_encoder_with_depth(&color, &depth, clear_color);
                        assert!(encoder.__backend_rejected().is_none(), "{encoder:?}");
                        assert_eq!(
                            device.recorded_encoder(&encoder),
                            Some(RecordedShape {
                                width: 64,
                                height: 64,
                                pixel_format: MTLPixelFormat::RGBA8Unorm,
                                clear_color: clear_color_f64(clear_color),
                                load_action: MTLLoadAction::Clear,
                                store_action: MTLStoreAction::Store,
                                depth: Some(RecordedDepth {
                                    pixel_format: MTLPixelFormat::Depth32Float,
                                    clear_depth: f64::from(clear_value),
                                    load_action: MTLLoadAction::Clear,
                                    store_action: MTLStoreAction::Store,
                                }),
                            })
                        );
                    }
                }
            }
            assert_eq!(state(&device).0, 12);
        }

        // REND-100
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn create_render_encoder_with_depth_accepts_a_non_default_clear_color() {
            let device = new_graphics_device();
            let (color, depth) = depth_pair(&device, 64);
            for clear_color in [
                [1.0, 0.0, 0.0, 1.0],
                [0.0, 0.0, 0.0, 0.0],
                [0.5, 0.25, 0.125, 1.0],
            ] {
                let encoder = device.create_render_encoder_with_depth(&color, &depth, clear_color);
                assert!(encoder.__backend_rejected().is_none(), "{encoder:?}");
                let shape = device.recorded_encoder(&encoder).expect("recorded");
                assert_eq!(shape.clear_color, clear_color_f64(clear_color));
            }
        }

        // REND-16
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn lost_and_foreign_device_are_rejected_without_touching_the_tables() {
            let device = new_graphics_device();
            let other = new_graphics_device();
            let (color, depth) = depth_pair(&device, 64);
            let (foreign_color, foreign_depth) = depth_pair(&other, 64);
            let before = state(&device);
            for encoder in [
                device.create_render_encoder(&foreign_color),
                device.create_render_encoder_with_depth(&foreign_color, &depth, [0.0; 4]),
                device.create_render_encoder_with_depth(&color, &foreign_depth, [0.0; 4]),
            ] {
                assert_eq!(
                    encoder.__backend_rejected(),
                    Some(&ContractError::DeviceMismatch)
                );
                assert_eq!(encoder.__backend_id(), 0);
                assert!(device.recorded_encoder(&encoder).is_none());
                assert_eq!(state(&device), before);
            }
            device
                .enter_lost(DeviceLostReason::Unknown, "render_encoder_device_tests")
                .expect("enter the lost state");
            let generation = device.current_generation();
            for encoder in [
                device.create_render_encoder(&color),
                device.create_render_encoder_with_depth(&color, &depth, [0.0; 4]),
            ] {
                assert_eq!(
                    encoder.__backend_rejected(),
                    Some(&ContractError::DeviceLost { generation })
                );
                assert_eq!(encoder.__backend_id(), 0);
                assert!(device.recorded_encoder(&encoder).is_none());
                assert_eq!(state(&device), before);
            }
        }

        // REND-16
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn unknown_and_mismatched_targets_are_rejected_with_the_operation_name() {
            let device = new_graphics_device();
            let (color, depth) = depth_pair(&device, 64);
            let (small_color, small_depth) = depth_pair(&device, 32);
            let alone = device
                .create_offscreen_target(64, 64, PixelFormat::Rgba8Unorm)
                .expect("create color target");
            let one = "create_render_encoder";
            let two = "create_render_encoder_with_depth";
            // 破棄した描画先と、表に無い識別子。
            let stale = RenderTargetHandle::__backend_new(
                alone.__backend_generation(),
                alone.__backend_id(),
                device.id,
            );
            let unknown = RenderTargetHandle::__backend_new(
                alone.__backend_generation(),
                u64::MAX,
                device.id,
            );
            device.destroy_offscreen_target(alone);
            let before = state(&device);
            for handle in [&stale, &unknown] {
                assert_invalid(&device, before, &device.create_render_encoder(handle), one);
                assert_invalid(
                    &device,
                    before,
                    &device.create_render_encoder_with_depth(handle, &depth, [0.0; 4]),
                    two,
                );
                assert_invalid(
                    &device,
                    before,
                    &device.create_render_encoder_with_depth(&color, handle, [0.0; 4]),
                    two,
                );
            }
            // 組の拒否。
            assert_invalid(&device, before, &device.create_render_encoder(&depth), one);
            assert_invalid(
                &device,
                before,
                &device.create_render_encoder_with_depth(&depth, &small_depth, [0.0; 4]),
                two,
            );
            assert_invalid(
                &device,
                before,
                &device.create_render_encoder_with_depth(&color, &small_color, [0.0; 4]),
                two,
            );
            assert_invalid(
                &device,
                before,
                &device.create_render_encoder_with_depth(&depth, &depth, [0.0; 4]),
                two,
            );
            assert_invalid(
                &device,
                before,
                &device.create_render_encoder_with_depth(&color, &small_depth, [0.0; 4]),
                two,
            );
            // 拒否の後の作成は通る。
            let encoder = device.create_render_encoder(&color);
            assert!(encoder.__backend_rejected().is_none(), "{encoder:?}");
            let encoder = device.create_render_encoder_with_depth(&color, &depth, [0.0; 4]);
            assert!(encoder.__backend_rejected().is_none(), "{encoder:?}");
        }

        // REND-16
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn identifiers_count_up_and_rejections_do_not_skip() {
            let device = new_graphics_device();
            let (color, depth) = depth_pair(&device, 64);
            let first = device.create_render_encoder(&color);
            let second = device.create_render_encoder_with_depth(&color, &depth, [0.0; 4]);
            assert_eq!((first.__backend_id(), second.__backend_id()), (1, 2));
            let rejected = device.create_render_encoder(&depth);
            assert!(rejected.__backend_rejected().is_some());
            assert_eq!(rejected.__backend_id(), 0);
            let third = device.create_render_encoder(&color);
            assert_eq!(third.__backend_id(), 3);
        }

        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dropping_the_device_with_open_recordings_is_safe() {
            let device = new_graphics_device();
            let (color, depth) = depth_pair(&device, 64);
            let _ = device.create_render_encoder(&color);
            let _ = device.create_render_encoder(&color);
            let _ = device.create_render_encoder_with_depth(&color, &depth, [0.0; 4]);
            assert_eq!(state(&device).0, 3);
            drop(device);
        }

        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn draw_and_submit_render_are_unsupported_on_a_created_recording() {
            let device = new_graphics_device();
            let target = device
                .create_offscreen_target(64, 64, PixelFormat::Rgba8Unorm)
                .expect("create color target");
            let mut encoder = device.create_render_encoder(&target);
            let pipeline = PipelineHandle::__backend_new(1, device.id);
            let buffer = BufferHandle::__backend_new(
                device.current_generation(),
                1,
                device.id,
                16,
                BufferUsage::VERTEX,
            );
            assert_eq!(
                device.draw(&mut encoder, &pipeline, &buffer, 3),
                Err(ContractError::Unsupported {
                    op: "draw",
                    backend: BACKEND
                })
            );
            assert_eq!(
                device.submit_render(encoder, &[]).err(),
                Some(ContractError::Unsupported {
                    op: "submit_render",
                    backend: BACKEND
                })
            );
        }
    }

    /// 描画先の作成の 2 つの口が Metal の device の上で作るテクスチャの形を確かめる、device に触る試験専用の module
    /// （TASK-377 のポインタ）。実機の回でだけ流す。
    #[cfg(all(test, feature = "graphics"))]
    mod offscreen_target_device_tests {
        use super::*;
        use fandhe_silicon_core::graphics::{
            CompareFunction, DepthConfig, DepthFormat, GraphicsOps, PixelFormat,
        };

        /// `Graphics` の device を具体型で作る。具体型で形を読むため、`request_with` を通さず同じ手順で作る。
        fn new_graphics_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            let mut created = MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            );
            created.graphics_enabled = true;
            created
        }

        fn depth_config() -> DepthConfig {
            DepthConfig {
                format: DepthFormat::Depth32Float,
                clear_value: 1.0,
                compare: CompareFunction::Less,
                write_enabled: true,
            }
        }

        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn color_target_has_the_expected_texture_shape() {
            // TEX-1
            let device = new_graphics_device();
            let target = device
                .create_offscreen_target(1280, 720, PixelFormat::Rgba8Unorm)
                .expect("create color target");
            assert_eq!(
                device.target_shape(&target),
                Some(TargetShape {
                    width: 1280,
                    height: 720,
                    pixel_format: MTLPixelFormat::RGBA8Unorm,
                    storage_mode: MTLStorageMode::Private,
                    usage: MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead,
                    texture_type: MTLTextureType::Type2D,
                    mipmap_level_count: 1,
                    sample_count: 1,
                })
            );
        }

        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn color_and_depth_targets_have_the_expected_texture_shapes() {
            // TEX-3
            let device = new_graphics_device();
            let (color, depth) = device
                .create_offscreen_target_with_depth(
                    1280,
                    720,
                    PixelFormat::Rgba8Unorm,
                    depth_config(),
                )
                .expect("create color and depth targets");
            assert_ne!(color.__backend_id(), depth.__backend_id());
            assert_eq!(
                device.target_shape(&depth),
                Some(TargetShape {
                    width: 1280,
                    height: 720,
                    pixel_format: MTLPixelFormat::Depth32Float,
                    storage_mode: MTLStorageMode::Private,
                    usage: MTLTextureUsage::RenderTarget,
                    texture_type: MTLTextureType::Type2D,
                    mipmap_level_count: 1,
                    sample_count: 1,
                })
            );
            let alone = device
                .create_offscreen_target(1280, 720, PixelFormat::Rgba8Unorm)
                .expect("create color target alone");
            assert_eq!(device.target_shape(&color), device.target_shape(&alone));
        }
    }

    /// `Bgra8Unorm`・`Rgba32Float` の描画先の作成の後に、テクスチャの形と 1 画素のバイト数を読む試験（TASK-380）。
    #[cfg(all(test, feature = "graphics"))]
    mod offscreen_format_device_tests {
        use super::*;
        use crate::backend_metal::offscreen_target_plan;
        use fandhe_silicon_core::graphics::{GraphicsOps, PixelFormat};

        fn new_graphics_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            let mut created = MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            );
            created.graphics_enabled = true;
            created
        }

        fn check(format: PixelFormat, metal: MTLPixelFormat, bytes_per_pixel: u64) {
            let device = new_graphics_device();
            for (w, h) in [(1u32, 1u32), (1280, 720)] {
                let target = device
                    .create_offscreen_target(w, h, format)
                    .expect("create color target");
                assert_eq!(
                    device.target_shape(&target),
                    Some(TargetShape {
                        width: w as usize,
                        height: h as usize,
                        pixel_format: metal,
                        storage_mode: MTLStorageMode::Private,
                        usage: MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead,
                        texture_type: MTLTextureType::Type2D,
                        mipmap_level_count: 1,
                        sample_count: 1,
                    })
                );
                assert_eq!(
                    offscreen_target_plan(w, h, device.limits.max_texture_size, format, None),
                    Ok((u64::from(w) * u64::from(h) * bytes_per_pixel, None))
                );
            }
        }

        /// TEX-7: `Bgra8Unorm` の描画先が `BGRA8Unorm` で作られ、1 画素 4 バイトで数えられる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn bgra8unorm_target_is_bgra8_with_four_bytes_per_pixel() {
            check(PixelFormat::Bgra8Unorm, MTLPixelFormat::BGRA8Unorm, 4);
        }

        /// `Rgba32Float` の描画先が `RGBA32Float` で作られ、1 画素 16 バイトで数えられる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn rgba32float_target_is_rgba32float_with_sixteen_bytes_per_pixel() {
            check(PixelFormat::Rgba32Float, MTLPixelFormat::RGBA32Float, 16);
        }
    }

    /// `Rgba8Unorm` の描画先をいくつかの大きさで作り、テクスチャの形とバイト数を照らす、device に触る試験（TASK-381）。
    #[cfg(all(test, feature = "graphics"))]
    mod offscreen_size_device_tests {
        use super::*;
        use crate::backend_metal::offscreen_target_plan;
        use fandhe_silicon_core::graphics::{GraphicsOps, PixelFormat};

        fn new_graphics_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            let mut created = MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            );
            created.graphics_enabled = true;
            created
        }

        // TEX-38
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn rgba8unorm_targets_have_requested_sizes_and_four_bytes_per_pixel() {
            let device = new_graphics_device();
            let sizes = [
                (1u32, 1u32),
                (640, 480),
                (1920, 1080),
                (4096, 4096),
                (16384, 1),
                (1, 16384),
            ];
            for (w, h) in sizes {
                let target = device
                    .create_offscreen_target(w, h, PixelFormat::Rgba8Unorm)
                    .expect("create color target");
                assert_eq!(
                    device.target_shape(&target),
                    Some(TargetShape {
                        width: w as usize,
                        height: h as usize,
                        pixel_format: MTLPixelFormat::RGBA8Unorm,
                        storage_mode: MTLStorageMode::Private,
                        usage: MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead,
                        texture_type: MTLTextureType::Type2D,
                        mipmap_level_count: 1,
                        sample_count: 1,
                    })
                );
                assert_eq!(
                    offscreen_target_plan(
                        w,
                        h,
                        device.limits.max_texture_size,
                        PixelFormat::Rgba8Unorm,
                        None
                    ),
                    Ok((u64::from(w) * u64::from(h) * 4, None))
                );
                device.destroy_offscreen_target(target);
            }
        }
    }

    /// 描画先の作成の 2 つの口の、Metal の呼び出しの前の拒否と、作れなかったときの値を、描画先の表と作成の回数と合わせて
    /// 確かめる、device に触る試験専用の module（TASK-382 のポインタ）。実機の回でだけ流す。
    #[cfg(all(test, feature = "graphics"))]
    mod offscreen_check_device_tests {
        use super::*;
        use fandhe_silicon_core::graphics::{
            CompareFunction, DepthConfig, DepthFormat, GraphicsOps, PixelFormat,
        };

        const FORMATS: [(PixelFormat, u64); 3] = [
            (PixelFormat::Rgba8Unorm, 4),
            (PixelFormat::Bgra8Unorm, 4),
            (PixelFormat::Rgba32Float, 16),
        ];

        /// `Graphics` の device を、`max_texture_size` を指定して具体型で作る。
        /// 上限は `MAX_TEXTURE_SIZE` 以下に限る（超える大きさは Metal に渡せない）。
        fn new_graphics_device(max_texture_size: u32) -> MetalDevice {
            assert!(max_texture_size <= MAX_TEXTURE_SIZE);
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            let mut created = MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size,
                },
                device,
                queue,
            );
            created.graphics_enabled = true;
            created
        }

        fn depth_config() -> DepthConfig {
            DepthConfig {
                format: DepthFormat::Depth32Float,
                clear_value: 1.0,
                compare: CompareFunction::Less,
                write_enabled: true,
            }
        }

        /// 0 と、`max` を超える幅・高さ。両方が外れる組も含む。
        fn rejected_sizes(max: u32) -> [(u32, u32); 6] {
            let over = max + 1;
            [(0, 1), (1, 0), (0, 0), (over, 1), (1, over), (0, over)]
        }

        /// (表にある描画先の数, 次に払い出す識別子, 作成を呼びに来た回数)。
        fn state(device: &MetalDevice) -> (usize, u64, u64) {
            let table = device.lock_targets();
            (
                table.map.len(),
                table.next_id,
                device.target_creation.calls.load(Ordering::SeqCst),
            )
        }

        /// 2 つの口に同じ幅・高さ・形式を渡したときのエラー。`Ok` は試験の失敗。
        fn errors(device: &MetalDevice, w: u32, h: u32, format: PixelFormat) -> [ContractError; 2] {
            [
                device
                    .create_offscreen_target(w, h, format)
                    .expect_err("color target"),
                device
                    .create_offscreen_target_with_depth(w, h, format, depth_config())
                    .expect_err("color and depth targets"),
            ]
        }

        /// 0 と上限超過は、3 つの形式と 2 つの口のどれでも `InvalidArgument` で、呼び直しても同じ値になり、Metal の作成を呼ばず、
        /// 描画先の表も次の識別子も変えない。その後の作成は通る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn zero_and_over_limit_sizes_are_rejected_before_the_metal_call() {
            let device = new_graphics_device(MAX_TEXTURE_SIZE);
            for (format, _) in FORMATS {
                for (w, h) in rejected_sizes(MAX_TEXTURE_SIZE) {
                    let first = errors(&device, w, h, format);
                    for error in &first {
                        assert!(
                            matches!(error, ContractError::InvalidArgument(_)),
                            "{w}x{h} {format:?}: {error:?}"
                        );
                    }
                    assert_eq!(errors(&device, w, h, format), first);
                }
            }
            assert_eq!(state(&device), (0, 1, 0));
            let target = device
                .create_offscreen_target(1, 1, PixelFormat::Rgba8Unorm)
                .expect("create after the rejections");
            assert_eq!(target.__backend_id(), 1);
            assert_eq!(state(&device), (1, 2, 1));
        }

        /// 境界は device が持つ `max_texture_size` で決まる。上限を 8 にした device で、8×8 は通り、9 は拒む。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn the_boundary_is_the_limit_held_by_the_device() {
            let device = new_graphics_device(8);
            for (w, h) in rejected_sizes(8) {
                for error in errors(&device, w, h, PixelFormat::Rgba8Unorm) {
                    assert!(matches!(error, ContractError::InvalidArgument(_)));
                }
            }
            assert_eq!(state(&device), (0, 1, 0));
            device
                .create_offscreen_target(8, 8, PixelFormat::Rgba8Unorm)
                .expect("color target at the limit");
            device
                .create_offscreen_target_with_depth(8, 8, PixelFormat::Rgba8Unorm, depth_config())
                .expect("color and depth targets at the limit");
            assert_eq!(state(&device), (3, 4, 3));
        }

        /// 色のテクスチャが作れなかったことにすると、2 つの口とも、色の形式の 1 画素のバイト数 × 幅 × 高さの `AllocationFailed` で、
        /// 表は変わらず、深度の作成は呼ばない。その後の作成は通る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn an_injected_color_failure_reports_the_bytes_of_the_color_format() {
            let (w, h) = (64, 32);
            for (format, bytes_per_pixel) in FORMATS {
                let device = new_graphics_device(MAX_TEXTURE_SIZE);
                let failed = ContractError::AllocationFailed {
                    requested_bytes: u64::from(w) * u64::from(h) * bytes_per_pixel,
                };
                device.target_creation.fail_nth_from_now(1);
                assert_eq!(
                    device
                        .create_offscreen_target(w, h, format)
                        .expect_err("color target"),
                    failed
                );
                assert_eq!(state(&device), (0, 1, 1));
                device.target_creation.fail_nth_from_now(1);
                assert_eq!(
                    device
                        .create_offscreen_target_with_depth(w, h, format, depth_config())
                        .expect_err("color and depth targets"),
                    failed
                );
                assert_eq!(state(&device), (0, 1, 2));
                device
                    .create_offscreen_target(w, h, format)
                    .expect("create after the failures");
                assert_eq!(state(&device), (1, 2, 3));
            }
        }

        /// 深度のテクスチャが作れなかったことにすると、色の形式によらず 4 × 幅 × 高さの `AllocationFailed` で、先に作った色は表に残らない。
        /// 外した識別子は再び払い出さない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn an_injected_depth_failure_reports_the_depth_bytes_and_removes_the_color() {
            let (w, h) = (64, 32);
            for (format, _) in FORMATS {
                let device = new_graphics_device(MAX_TEXTURE_SIZE);
                device.target_creation.fail_nth_from_now(2);
                assert_eq!(
                    device
                        .create_offscreen_target_with_depth(w, h, format, depth_config())
                        .expect_err("color and depth targets"),
                    ContractError::AllocationFailed {
                        requested_bytes: u64::from(w) * u64::from(h) * 4
                    }
                );
                assert_eq!(state(&device), (0, 2, 2));
                let (color, depth) = device
                    .create_offscreen_target_with_depth(w, h, format, depth_config())
                    .expect("create after the failure");
                assert_eq!((color.__backend_id(), depth.__backend_id()), (2, 3));
                assert_eq!(state(&device), (2, 4, 4));
            }
        }

        /// ロストの後は、0 と上限超過の入力でも `InvalidArgument` ではなく、その時点の世代の `DeviceLost` を返し、表を変えない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn rejected_sizes_are_device_lost_after_a_loss() {
            let device = new_graphics_device(MAX_TEXTURE_SIZE);
            let before = device.current_generation();
            device
                .enter_lost(DeviceLostReason::Unknown, "offscreen_check_device_tests")
                .expect("enter the lost state");
            let generation = device.current_generation();
            assert_ne!(generation, before);
            for (w, h) in rejected_sizes(MAX_TEXTURE_SIZE) {
                for error in errors(&device, w, h, PixelFormat::Rgba8Unorm) {
                    assert_eq!(error, ContractError::DeviceLost { generation });
                }
            }
            assert_eq!(state(&device), (0, 1, 0));
        }
    }

    /// 描画のパイプラインの作成の 2 つの口を Metal の device の上で確かめ、表の項目を読む、device に触る試験専用の module
    /// （TASK-842 のポインタ）。実機の回でだけ流す。Metal の API の検証（`MTL_DEBUG_LAYER=1`）を有効にして流すと、検証が
    /// 異常終了させる入力では試験のプロセスごと落ちるので、異常終了の有無も見える。
    #[cfg(all(test, feature = "graphics"))]
    mod render_pipeline_device_tests {
        use super::*;
        use fandhe_silicon_core::execution::{
            FunctionConstant, FunctionConstantValue, MslFloatFunctions, MslMathMode,
        };

        /// 受けられる頂点・フラグメントの関数と、種類の違う関数として渡す compute の関数。
        const SHADERS: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            vertex float4 plain_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]],\n\
                constant float4& scale [[buffer(1)]]) {\n\
                return points[id] * scale;\n\
            }\n\
            vertex float4 flipped_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]],\n\
                constant float4& scale [[buffer(1)]]) {\n\
                return points[id].yxzw * scale;\n\
            }\n\
            fragment float4 flat_fragment() { return float4(1.0); }\n\
            kernel void compute_entry(device uint* out [[buffer(0)]]) { out[0] = 1; }\n";

        // 次の 3 つは 1 つの試験だけが使う。ほかの試験が巻き込まれないように、ソースを分ける。

        /// 頂点の記述子から入力を受ける頂点関数。
        const ATTRIBUTE_SHADER: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            struct Attributes { float4 position [[attribute(0)]]; };\n\
            vertex float4 attribute_vertex(Attributes in [[stage_in]]) { return in.position; }\n";

        /// 色の添え物 0 に整数を書くフラグメント関数。
        const INTEGER_SHADER: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            fragment uint4 integer_fragment() { return uint4(1); }\n";

        /// 色の添え物 0 と 1 に書くフラグメント関数。
        const TWO_COLOR_SHADER: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            struct TwoColors { float4 first [[color(0)]]; float4 second [[color(1)]]; };\n\
            fragment TwoColors two_color_fragment() {\n\
                TwoColors out;\n\
                out.first = float4(1.0);\n\
                out.second = float4(0.5);\n\
                return out;\n\
            }\n";

        /// 必須の function constant（番号 3）を、頂点とフラグメントの両方の関数が使うソース。
        const CONSTANT_SHADERS: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            constant uint shade [[function_constant(3)]];\n\
            vertex float4 constant_vertex(uint id [[vertex_id]]) { return float4(float(id + shade)); }\n\
            fragment float4 constant_fragment() { return float4(float(shade)); }\n";

        fn new_graphics_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            let mut created = MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            );
            created.graphics_enabled = true;
            created
        }

        fn msl<'a>(source: &'a str, entry_point: &'a str) -> PipelineInput<'a> {
            PipelineInput::Msl {
                source,
                entry_point,
            }
        }

        fn layout() -> BindingLayout {
            BindingLayout::new(vec![0, 1])
        }

        /// `SHADERS` の 2 つの関数から、深度なしのパイプラインを作る。
        fn create(
            device: &MetalDevice,
            vertex: &str,
            fragment: &str,
        ) -> Result<PipelineHandle, ContractError> {
            device.create_render_pipeline(msl(SHADERS, vertex), msl(SHADERS, fragment), &layout())
        }

        /// 描画の表の件数・compute の表の件数・次に払い出す番号。
        fn tables(device: &MetalDevice) -> (usize, usize, u64) {
            let pipelines = device.lock_pipelines();
            (
                pipelines.render.len(),
                pipelines.map.len(),
                pipelines.next_id.load(Ordering::SeqCst),
            )
        }

        /// 表の項目の形式と `layout` の slot が期待の値で、状態がこの device のものであることを照らす。
        fn assert_entry(
            device: &MetalDevice,
            pipeline: &PipelineHandle,
            depth_format: Option<DepthFormat>,
        ) {
            assert_eq!(pipeline.__backend_device_id(), device.id);
            let pipelines = device.lock_pipelines();
            let entry = pipelines
                .render
                .get(&pipeline.__backend_id())
                .expect("the entry is in the render table");
            assert_eq!(entry.color_format, PixelFormat::Rgba8Unorm);
            assert_eq!(entry.depth_format, depth_format);
            assert_eq!(entry.layout.slots, [0, 1]);
            // 値は機材の識別子なので、食い違っても出力に出さない。
            assert!(
                entry.state.device().registryID() == device.device.registryID(),
                "the pipeline state belongs to another device"
            );
        }

        /// 作成が `ArtifactRejected` で、`kind` が期待の値、理由が `prefix` で始まることを照らす。
        fn assert_rejected(
            result: Result<PipelineHandle, ContractError>,
            expected_kind: &str,
            prefix: &str,
        ) {
            match result {
                Err(ContractError::ArtifactRejected { kind, reason }) => {
                    assert_eq!(kind, expected_kind, "{reason}");
                    assert!(reason.starts_with(prefix), "{reason}");
                }
                Err(other) => panic!("expected {expected_kind}, got {other:?}"),
                Ok(_) => panic!("expected {expected_kind}, got a pipeline"),
            }
        }

        /// 作られるか、状態の作成で拒まれるかのどちらかで、表がその結果と合うことを照らす。
        /// どちらになったかは標準エラーに 1 行出す（値は決めない）。
        fn assert_created_or_rejected(case: &str, fragment: PipelineInput<'_>) {
            let device = new_graphics_device();
            match device.create_render_pipeline(msl(SHADERS, "plain_vertex"), fragment, &layout()) {
                Ok(pipeline) => {
                    eprintln!("{case}: created");
                    assert_entry(&device, &pipeline, None);
                    assert_eq!(tables(&device), (1, 0, 2));
                }
                Err(ContractError::ArtifactRejected { kind, reason }) => {
                    eprintln!("{case}: rejected: {reason}");
                    assert_eq!(kind, "render-pipeline", "{reason}");
                    assert!(
                        reason.starts_with("pipeline state creation failed: "),
                        "{reason}"
                    );
                    assert_eq!(tables(&device), (0, 0, 1));
                }
                Err(other) => panic!("{case}: {other:?}"),
            }
        }

        // REND-3
        /// 頂点関数を変えた 2 回の作成が通り、番号が 1・2 で、表に色の形式・深度なし・`layout` の写しが残る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn two_vertex_functions_make_two_entries_without_depth() {
            let device = new_graphics_device();
            for (vertex, id) in [("plain_vertex", 1), ("flipped_vertex", 2)] {
                let pipeline = create(&device, vertex, "flat_fragment").expect("render pipeline");
                assert_eq!(pipeline.__backend_id(), id);
                assert_entry(&device, &pipeline, None);
            }
            assert_eq!(tables(&device), (2, 0, 3));
        }

        // REND-5
        /// 深度つきの作成が通り、表に深度の形式が残る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn the_depth_entry_point_records_the_depth_format() {
            let device = new_graphics_device();
            let pipeline = device
                .create_render_pipeline_with_depth(
                    msl(SHADERS, "plain_vertex"),
                    msl(SHADERS, "flat_fragment"),
                    &layout(),
                    DepthFormat::Depth32Float,
                )
                .expect("render pipeline with depth");
            assert_entry(&device, &pipeline, Some(DepthFormat::Depth32Float));
            assert_eq!(tables(&device), (1, 0, 2));
        }

        /// 受ける 4 つの入力の、頂点とフラグメントの 16 組が、どれもパイプラインになる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn every_pair_of_msl_inputs_makes_a_pipeline() {
            let constants = [FunctionConstant {
                index: 3,
                value: FunctionConstantValue::U32(1),
            }];
            let inputs = |plain: &'static str, constant: &'static str| {
                [
                    msl(SHADERS, plain),
                    PipelineInput::MslSpecialized {
                        source: CONSTANT_SHADERS,
                        entry_point: constant,
                        function_constants: &constants,
                    },
                    PipelineInput::MslWithOptions {
                        source: SHADERS,
                        entry_point: plain,
                        math_mode: MslMathMode::Safe,
                    },
                    PipelineInput::MslSpecializedWithOptions {
                        source: CONSTANT_SHADERS,
                        entry_point: constant,
                        function_constants: &constants,
                        math_mode: MslMathMode::Safe,
                        float_functions: MslFloatFunctions::Precise,
                    },
                ]
            };
            let device = new_graphics_device();
            for vertex in 0..4 {
                for fragment in 0..4 {
                    let [vs, fs] = [
                        (inputs("plain_vertex", "constant_vertex"), vertex),
                        (inputs("flat_fragment", "constant_fragment"), fragment),
                    ]
                    .map(|(all, at)| all.into_iter().nth(at).expect("one of four"));
                    let pipeline = device
                        .create_render_pipeline(vs, fs, &layout())
                        .unwrap_or_else(|e| panic!("pair ({vertex}, {fragment}): {e:?}"));
                    assert_entry(&device, &pipeline, None);
                }
            }
            assert_eq!(tables(&device), (16, 0, 17));
        }

        /// 壊れた MSL・無い入口・必須の function constant の不足は、悪い段の名前を載せた `msl` の拒否で、両方の段が
        /// 壊れていれば頂点の段の拒否。表と次の番号は変わらない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn rejected_sources_name_the_stage_and_leave_the_tables_unchanged() {
            let device = new_graphics_device();
            let cases = [
                (
                    "vertex float4 broken( {",
                    "broken",
                    "MSL compilation failed: ",
                ),
                (
                    SHADERS,
                    "missing_entry",
                    "entry point `missing_entry` was not found",
                ),
            ];
            for (source, entry, reason) in cases {
                assert_rejected(
                    device.create_render_pipeline(
                        msl(source, entry),
                        msl(SHADERS, "flat_fragment"),
                        &layout(),
                    ),
                    "msl",
                    &format!("vertex stage: {reason}"),
                );
                assert_rejected(
                    device.create_render_pipeline(
                        msl(SHADERS, "plain_vertex"),
                        msl(source, entry),
                        &layout(),
                    ),
                    "msl",
                    &format!("fragment stage: {reason}"),
                );
                assert_rejected(
                    device.create_render_pipeline(
                        msl(source, entry),
                        msl(source, entry),
                        &layout(),
                    ),
                    "msl",
                    &format!("vertex stage: {reason}"),
                );
            }
            let reason = "required function constant at index 3 was not provided";
            assert_rejected(
                device.create_render_pipeline(
                    msl(CONSTANT_SHADERS, "constant_vertex"),
                    msl(SHADERS, "flat_fragment"),
                    &layout(),
                ),
                "msl",
                &format!("vertex stage: {reason}"),
            );
            assert_rejected(
                device.create_render_pipeline_with_depth(
                    msl(SHADERS, "plain_vertex"),
                    msl(CONSTANT_SHADERS, "constant_fragment"),
                    &layout(),
                    DepthFormat::Depth32Float,
                ),
                "msl",
                &format!("fragment stage: {reason}"),
            );
            assert_eq!(tables(&device), (0, 0, 1));
        }

        /// 段と種類の合わない関数は、状態の作成に渡す前に拒む。どちらの口でも同じで、表と次の番号は変わらない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn functions_of_another_kind_are_rejected_before_the_pipeline_state() {
            let device = new_graphics_device();
            let vertex_reason = "vertex stage: entry point is not a vertex function";
            let fragment_reason = "fragment stage: entry point is not a fragment function";
            for (vertex, fragment, reason) in [
                ("compute_entry", "flat_fragment", vertex_reason),
                ("flat_fragment", "flat_fragment", vertex_reason),
                ("plain_vertex", "compute_entry", fragment_reason),
                ("plain_vertex", "plain_vertex", fragment_reason),
            ] {
                let expected = || ContractError::ArtifactRejected {
                    kind: "msl",
                    reason: reason.into(),
                };
                assert_eq!(
                    create(&device, vertex, fragment).map(|_| ()),
                    Err(expected()),
                    "{vertex}, {fragment}"
                );
                assert_eq!(
                    device
                        .create_render_pipeline_with_depth(
                            msl(SHADERS, vertex),
                            msl(SHADERS, fragment),
                            &layout(),
                            DepthFormat::Depth32Float,
                        )
                        .map(|_| ()),
                    Err(expected()),
                    "{vertex}, {fragment}, with depth"
                );
            }
            assert_eq!(tables(&device), (0, 0, 1));
        }

        /// 頂点の記述子なしでは入力を受けられない `[[stage_in]]` の頂点関数は、状態の作成の失敗として拒まれる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn vertex_function_with_stage_in_and_no_vertex_descriptor_is_rejected() {
            let device = new_graphics_device();
            assert_rejected(
                device.create_render_pipeline(
                    msl(ATTRIBUTE_SHADER, "attribute_vertex"),
                    msl(SHADERS, "flat_fragment"),
                    &layout(),
                ),
                "render-pipeline",
                "pipeline state creation failed: ",
            );
            assert_eq!(tables(&device), (0, 0, 1));
        }

        /// 色の添え物 0 の形式と合わない整数の出力のフラグメント関数は、作られるか状態の作成で拒まれ、異常終了しない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn fragment_function_with_an_integer_output_is_handled_without_abort() {
            assert_created_or_rejected("integer output", msl(INTEGER_SHADER, "integer_fragment"));
        }

        /// 形式を設定していない色の添え物 1 にも書くフラグメント関数は、作られるか状態の作成で拒まれ、異常終了しない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn fragment_function_writing_color_1_is_handled_without_abort() {
            assert_created_or_rejected(
                "color(1) output",
                msl(TWO_COLOR_SHADER, "two_color_fragment"),
            );
        }

        /// compute と描画のパイプラインは 1 つの源の番号を分け合い、それぞれの表にだけ入る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn compute_and_render_pipelines_share_one_id_sequence() {
            let device = new_graphics_device();
            let compute = || {
                device
                    .create_pipeline(msl(SHADERS, "compute_entry"), &BindingLayout::new(vec![0]))
                    .expect("compute pipeline")
                    .__backend_id()
            };
            let render = || {
                create(&device, "plain_vertex", "flat_fragment")
                    .expect("render pipeline")
                    .__backend_id()
            };
            assert_eq!([compute(), render(), compute(), render()], [1, 2, 3, 4]);
            assert_eq!(tables(&device), (2, 2, 5));
            let pipelines = device.lock_pipelines();
            assert!([1, 3].iter().all(|id| pipelines.map.contains_key(id)));
            assert!([2, 4].iter().all(|id| pipelines.render.contains_key(id)));
        }
    }

    /// PVRTC の 8 つの画素形式で 2D テクスチャの作成だけを試みる、device に触る試験専用の module。
    /// `pvrtc-probe` を付けた試験のビルドでだけ有効で、実機の回でだけ流す。公開の口・型の値・表の行は持たない。
    #[cfg(all(test, feature = "pvrtc-probe"))]
    mod pvrtc_create_tests {
        use objc2_metal::{
            MTLCreateSystemDefaultDevice, MTLDevice, MTLGPUFamily, MTLPixelFormat, MTLStorageMode,
            MTLTextureDescriptor, MTLTextureUsage,
        };

        /// 作成を試みるテクスチャの幅と高さ（mip は 1 段）。
        const SIZE: usize = 32;

        /// 試みる PVRTC の画素形式（出力の行の名前と定数）。
        #[allow(deprecated)]
        const PVRTC_FORMATS: [(&str, MTLPixelFormat); 8] = [
            ("PVRTC_RGB_2BPP", MTLPixelFormat::PVRTC_RGB_2BPP),
            ("PVRTC_RGB_2BPP_sRGB", MTLPixelFormat::PVRTC_RGB_2BPP_sRGB),
            ("PVRTC_RGB_4BPP", MTLPixelFormat::PVRTC_RGB_4BPP),
            ("PVRTC_RGB_4BPP_sRGB", MTLPixelFormat::PVRTC_RGB_4BPP_sRGB),
            ("PVRTC_RGBA_2BPP", MTLPixelFormat::PVRTC_RGBA_2BPP),
            ("PVRTC_RGBA_2BPP_sRGB", MTLPixelFormat::PVRTC_RGBA_2BPP_sRGB),
            ("PVRTC_RGBA_4BPP", MTLPixelFormat::PVRTC_RGBA_4BPP),
            ("PVRTC_RGBA_4BPP_sRGB", MTLPixelFormat::PVRTC_RGBA_4BPP_sRGB),
        ];

        /// 判定を出力する GPU family。
        const FAMILIES: [(&str, MTLGPUFamily); 9] = [
            ("Apple2", MTLGPUFamily::Apple2),
            ("Apple3", MTLGPUFamily::Apple3),
            ("Apple4", MTLGPUFamily::Apple4),
            ("Apple5", MTLGPUFamily::Apple5),
            ("Apple6", MTLGPUFamily::Apple6),
            ("Apple7", MTLGPUFamily::Apple7),
            ("Apple8", MTLGPUFamily::Apple8),
            ("Apple9", MTLGPUFamily::Apple9),
            ("Mac2", MTLGPUFamily::Mac2),
        ];

        /// 既定の device で PVRTC の形式ごとに作成を試み、`pvrtc:` の行と `family:` の行を標準出力に出す。
        /// 作成の成否は値として出すだけで assert せず、device が取れたことと 8 形式の行が出たことだけを確かめる。
        /// COVT-141
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn pvrtc_formats_attempt_texture_creation() {
            let device = MTLCreateSystemDefaultDevice().expect("default Metal device");
            for (name, family) in FAMILIES {
                println!("family: {name}={}", device.supportsFamily(family));
            }
            let mut rows = Vec::new();
            for (name, format) in PVRTC_FORMATS {
                // SAFETY: texture2DDescriptorWithPixelFormat_width_height_mipmapped に渡す幅と高さは
                // 試験の定数 `SIZE`（32）で 0 ではなく、mipmap なしの 2D の記述子を作るだけである。
                // 作った記述子はこの関数の中だけで使い、外へ渡さない。
                let descriptor = unsafe {
                    MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                        format, SIZE, SIZE, false,
                    )
                };
                descriptor.setStorageMode(MTLStorageMode::Shared);
                descriptor.setUsage(MTLTextureUsage::ShaderRead);
                let created = device.newTextureWithDescriptor(&descriptor).is_some();
                let row = format!("pvrtc: format={name} created={created}");
                println!("{row}");
                rows.push(row);
            }
            assert_eq!(rows.len(), PVRTC_FORMATS.len());
            for (name, _) in PVRTC_FORMATS {
                let prefix = format!("pvrtc: format={name} ");
                assert_eq!(rows.iter().filter(|r| r.starts_with(&prefix)).count(), 1);
            }
        }
    }

    /// Metal の device に触る、破棄の試験（TASK-189 のポインタ）。実機の回でだけ流す。
    #[cfg(test)]
    mod teardown_device_tests {
        use super::*;
        use objc2_metal::MTLCommandBufferStatus;

        fn new_device() -> MetalDevice {
            // 具体型で数の口を読むため、`request_with` を通さず同じ手順で作る（`device_tests` と同じ形）。
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        /// 確定を遅らせて空の記録先を 1 つ投入し、印と、投入済みの表にあるコマンドバッファの写しを返す。
        ///
        /// 確定していないので、戻った時点では未完了。破棄の側（`Drop`・`destroy`）が溜めた確定を流して待つ。
        fn submit_one(device: &MetalDevice) -> (SubmitToken, Vec<CommandBuffer>) {
            device.hold_commits();
            let token = device.submit(device.create_encoder(), &[]).expect("submit");
            assert_eq!(device.poll(token), CompletionState::Pending);
            let buffers = device
                .lock_submissions()
                .pending
                .values()
                .flatten()
                .cloned()
                .collect();
            (token, buffers)
        }

        fn all_completed(buffers: &[CommandBuffer]) -> bool {
            buffers
                .iter()
                .all(|b| b.status() == MTLCommandBufferStatus::Completed)
        }

        type Seen = Arc<Mutex<Vec<CompletionState>>>;

        fn on_complete_recorder(device: &MetalDevice, token: SubmitToken) -> Seen {
            let seen: Seen = Arc::default();
            let sink = Arc::clone(&seen);
            device.on_complete(
                token,
                Box::new(move |state| sink.lock().unwrap().push(state)),
            );
            seen
        }

        /// DEV-148。開いている記録先を残したまま落としても、投入は増えず、記録先の表は空になる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dropping_with_an_open_encoder_submits_nothing_and_empties_the_table() {
            let device = new_device();
            let open = Arc::clone(&device.open);
            let encoder = device.create_encoder();
            assert_eq!(open.lock().len(), 1);
            assert_eq!(device.test_submitted_count(), 0);
            drop(device);
            assert!(open.lock().is_empty());
            drop(encoder);
            assert!(open.lock().is_empty());
        }

        /// DEV-148。登録の無い投入の直後に落としても、戻った時点でコマンドバッファは完了している。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dropping_right_after_submit_waits_for_the_submission() {
            let device = new_device();
            let (_token, buffers) = submit_one(&device);
            assert!(!buffers.is_empty());
            assert!(!all_completed(&buffers), "completed before the drop");
            drop(device);
            assert!(all_completed(&buffers));
        }

        /// DEV-148。登録の直後に落とすと、callback は 1 回だけ `Complete` で呼ばれる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dropping_right_after_on_complete_calls_it_once_with_complete() {
            let device = new_device();
            let (token, _buffers) = submit_one(&device);
            let seen = on_complete_recorder(&device, token);
            assert!(seen.lock().unwrap().is_empty(), "called before the drop");
            drop(device);
            assert_eq!(*seen.lock().unwrap(), [CompletionState::Complete]);
        }

        /// DEV-151。投入の直後に明示に破棄しても、戻った時点でコマンドバッファは完了している。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn destroying_right_after_submit_waits_for_the_submission() {
            let device = new_device();
            let (_token, buffers) = submit_one(&device);
            assert!(!all_completed(&buffers), "completed before the destroy");
            (Box::new(device) as Box<dyn Device>).destroy();
            assert!(all_completed(&buffers));
        }

        /// DEV-151。登録の直後に明示に破棄すると、callback は 1 回だけ `Lost` で呼ばれる（確定を遅らせているので未完了のまま破棄される）。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn destroying_right_after_on_complete_calls_it_once() {
            let device = new_device();
            let (token, _buffers) = submit_one(&device);
            let seen = on_complete_recorder(&device, token);
            assert!(seen.lock().unwrap().is_empty(), "called before the destroy");
            (Box::new(device) as Box<dyn Device>).destroy();
            let seen = seen.lock().unwrap();
            assert_eq!(seen.len(), 1);
            assert_eq!(seen[0], CompletionState::Lost);
        }

        /// ロストの通知と明示の破棄（`fault-injection` のビルドだけ）。
        #[cfg(feature = "fault-injection")]
        mod lost_notify {
            use super::*;
            use fandhe_silicon_core::fault::{HookFault, inject};

            fn notified(device: &MetalDevice) -> Arc<Mutex<Vec<DeviceLostReason>>> {
                let seen = Arc::new(Mutex::new(Vec::new()));
                let sink = Arc::clone(&seen);
                DeviceLostNotify::set_lost_callback(
                    device,
                    Box::new(move |reason| sink.lock().unwrap().push(reason)),
                );
                seen
            }

            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn destroy_notifies_destroyed_once() {
                let device = new_device();
                let seen = notified(&device);
                (Box::new(device) as Box<dyn Device>).destroy();
                assert_eq!(*seen.lock().unwrap(), [DeviceLostReason::Destroyed]);
            }

            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn destroy_after_a_simulated_loss_does_not_notify_again() {
                let device = new_device();
                let seen = notified(&device);
                inject(
                    device.fault_hooks(),
                    HookFault::DeviceLost(DeviceLostReason::Unknown),
                )
                .expect("loss");
                (Box::new(device) as Box<dyn Device>).destroy();
                assert_eq!(*seen.lock().unwrap(), [DeviceLostReason::Unknown]);
            }

            #[test]
            #[ignore = "touches the Metal device; run only in a dedicated device session"]
            fn drop_does_not_notify() {
                let device = new_device();
                let seen = notified(&device);
                drop(device);
                assert!(seen.lock().unwrap().is_empty());
            }
        }
    }

    #[cfg(test)]
    mod capability_device_tests {
        //! 能力の判定の材料の捕捉と、捕捉の失敗の差し込みの確かめ（TASK-173 のポインタ）。
        use super::*;
        use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
        use fandhe_silicon_core::error::UnsupportedReason;
        use fandhe_silicon_core::feature_key::{
            FEATURE_SHADER_F16, FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        };

        fn compute_request() -> DeviceRequest {
            DeviceRequest {
                backend: BackendKind::Metal,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            }
        }

        /// 捕捉の失敗を差し込んだ device の family の行は、`query` が `S0` を返し `Unsupported` を返さない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn capture_failure_gives_s0_and_not_unsupported() {
            let device = request_with(
                compute_request(),
                Faults {
                    capability_capture_fails: true,
                    ..Faults::default()
                },
            )
            .expect("request");
            assert_eq!(device.query(FEATURE_SHADER_F16), CapabilityLevel::S0);
            assert_eq!(
                device.query_ex(FEATURE_SHADER_F16),
                CapabilityQuery {
                    level: CapabilityLevel::S0,
                    unsupported_reason: None,
                    evidence: None,
                }
            );
            assert_eq!(
                device.query_ex(FEATURE_VULKAN_EXTERNAL_MEMORY_FD),
                CapabilityQuery {
                    level: CapabilityLevel::Unsupported,
                    unsupported_reason: Some(UnsupportedReason::NoApi),
                    evidence: None,
                }
            );
            assert_eq!(
                device.query_ex(FeatureId("feature:any")),
                UNLISTED_FEATURE_QUERY
            );
        }

        /// 差し込みの無い `request` が使う捕捉は、Apple の family の世代を取り出す。取り出した値を標準出力に出す。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn request_captures_the_apple_family() {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let snapshot = capture_capabilities(&device);
            println!("apple_family={:?}", snapshot.apple_family);
            assert!(snapshot.apple_family.is_some());
        }
    }

    #[cfg(test)]
    mod family_no_device_tests {
        //! `supportsFamily` の答えを `NO` に差し替えた device の能力の問合せの確かめ（TASK-185 のポインタ）。
        use super::super::family_answer_tests::EXPECTED;
        use super::*;
        use fandhe_silicon_core::error::UnsupportedReason;
        use fandhe_silicon_core::feature_key::FEATURE_VULKAN_EXTERNAL_MEMORY_FD;

        fn compute_request() -> DeviceRequest {
            DeviceRequest {
                backend: BackendKind::Metal,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            }
        }

        /// 世代が `ceiling` より高い `supportsFamily` に `NO` と答える device を作る。
        fn device_answering_no_above(ceiling: u8) -> Box<dyn Device> {
            request_with(
                compute_request(),
                Faults {
                    apple_family_no_above: Some(ceiling),
                    ..Faults::default()
                },
            )
            .expect("request")
        }

        // DEV-98
        /// 世代が `c`（0〜7）より高い `supportsFamily` に `NO` と答えた device で、family の 7 行の
        /// `query_ex` が表の値どおり、`query` が同じ段階。`NoApi` の行は変わらない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_no_above_the_ceiling_gives_the_table_values_over_the_device() {
            for ceiling in 0..=7u8 {
                let device = device_answering_no_above(ceiling);
                for (feature, values) in EXPECTED {
                    let want = values[usize::from(ceiling)];
                    assert_eq!(device.query_ex(feature), want, "{feature:?} {ceiling}");
                    assert_eq!(device.query(feature), want.level, "{feature:?} {ceiling}");
                }
                assert_eq!(
                    device.query_ex(FEATURE_VULKAN_EXTERNAL_MEMORY_FD),
                    CapabilityQuery {
                        level: CapabilityLevel::Unsupported,
                        unsupported_reason: Some(UnsupportedReason::NoApi),
                        evidence: None,
                    }
                );
            }
        }

        /// どの世代にも `NO` と答えた device は、テクスチャを作る操作の行の鍵に `Unsupported` を返し、作成も
        /// `Unsupported` で拒む。
        #[cfg(feature = "graphics")]
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn an_answered_no_gives_unsupported_for_the_create_texture_key() {
            use fandhe_silicon_core::capability::{API_DEVICE_CREATE_TEXTURE, CapabilityEvidence};
            use fandhe_silicon_core::texture::{TextureDimension, TextureExtent, TextureUsage};
            let device = device_answering_no_above(0);
            let want = CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NotSupported),
                evidence: Some(CapabilityEvidence::RuntimeApi),
            };
            assert_eq!(device.query_ex(API_DEVICE_CREATE_TEXTURE), want);
            assert_eq!(
                device.query(API_DEVICE_CREATE_TEXTURE),
                CapabilityLevel::Unsupported
            );
            let ops = device.textures().expect("textures");
            let d = TextureDescriptor::new(
                TextureDimension::D2,
                TextureExtent {
                    width: 8,
                    height: 8,
                    depth_or_array_layers: 1,
                },
                TextureFormat::Rgba8Unorm,
                TextureUsage::TEXTURE_BINDING,
            );
            assert_eq!(
                ops.create_texture(&d).err(),
                Some(ContractError::Unsupported {
                    op: "create_texture",
                    backend: BackendKind::Metal,
                })
            );
        }

        // DEV-98
        /// どの世代にも `NO` と答えた device の family の行は `Unsupported` で、捕捉の失敗を差し込んだ
        /// device の `S0` と違う。2 つの差し込みを重ねると捕捉の失敗の `S0` になる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn an_answered_no_is_distinct_from_the_capture_failure() {
            let failed = CapabilityQuery {
                level: CapabilityLevel::S0,
                unsupported_reason: None,
                evidence: None,
            };
            let no = device_answering_no_above(0);
            let capture_failed = request_with(
                compute_request(),
                Faults {
                    capability_capture_fails: true,
                    ..Faults::default()
                },
            )
            .expect("request");
            let both = request_with(
                compute_request(),
                Faults {
                    capability_capture_fails: true,
                    apple_family_no_above: Some(0),
                    ..Faults::default()
                },
            )
            .expect("request");
            for (feature, values) in EXPECTED {
                assert_eq!(no.query_ex(feature), values[0], "{feature:?}");
                assert_eq!(
                    no.query(feature),
                    CapabilityLevel::Unsupported,
                    "{feature:?}"
                );
                assert_eq!(capture_failed.query_ex(feature), failed, "{feature:?}");
                assert_eq!(both.query_ex(feature), failed, "{feature:?}");
            }
        }
    }

    #[cfg(test)]
    mod vulkan_only_feature_device_tests {
        //! Vulkan 専用の 4 機能の問合せの値の device の要る確かめ（TASK-1226 のポインタ）。
        use super::super::vulkan_only_feature_tests::EXPECTED;
        use super::*;
        use fandhe_silicon_core::feature_key::{
            FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF, FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
            FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32, FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING,
        };

        /// `ComputeOnly`（feature `graphics` があれば `Graphics` も）で開いた device の `query_ex` が `EXPECTED` で、
        /// `query` が `Unsupported`。プロファイルごとに値を 1 行で標準出力に出す。
        fn assert_no_api_over_the_device(key: FeatureId) {
            let mut profiles = vec![Profile::ComputeOnly];
            if cfg!(feature = "graphics") {
                profiles.push(Profile::Graphics);
            }
            for profile in profiles {
                let device = MetalDeviceProvider::request(DeviceRequest {
                    backend: BackendKind::Metal,
                    profile,
                    ownership: DeviceOwnership::ProductIndependent,
                })
                .expect("request");
                let q = device.query_ex(key);
                println!(
                    "query: profile={profile:?} feature={} level={:?} reason={:?} evidence={:?}",
                    key.0, q.level, q.unsupported_reason, q.evidence
                );
                assert_eq!(q, EXPECTED, "{profile:?} {key:?}");
                assert_eq!(
                    device.query(key),
                    CapabilityLevel::Unsupported,
                    "{profile:?} {key:?}"
                );
            }
        }

        // COVF-136
        /// `FEATURE_VULKAN_EXTERNAL_MEMORY_FD` は、開いた device で `Unsupported`・`NoApi`・根拠なし。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn external_memory_fd_is_no_api_over_the_device() {
            assert_no_api_over_the_device(FEATURE_VULKAN_EXTERNAL_MEMORY_FD);
        }

        // COVF-140
        /// `FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32` は、開いた device で `Unsupported`・`NoApi`・根拠なし。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn external_memory_win32_is_no_api_over_the_device() {
            assert_no_api_over_the_device(FEATURE_VULKAN_EXTERNAL_MEMORY_WIN32);
        }

        // COVF-178
        /// `FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF` は、開いた device で `Unsupported`・`NoApi`・根拠なし。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn external_memory_dma_buf_is_no_api_over_the_device() {
            assert_no_api_over_the_device(FEATURE_VULKAN_EXTERNAL_MEMORY_DMA_BUF);
        }

        // COVF-179
        /// `FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING` は、開いた device で `Unsupported`・`NoApi`・根拠なし。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn google_display_timing_is_no_api_over_the_device() {
            assert_no_api_over_the_device(FEATURE_VULKAN_GOOGLE_DISPLAY_TIMING);
        }
    }

    /// バッファのコピーとクリアの記録と、投入の後の内容・解放の扱いの device の要る確かめ（TASK-610 のポインタ）。
    ///
    /// 投入は単体試験のビルドで開くので、結果は `download_blocking` の読み戻しを host で作った期待と全バイトで比べる。
    #[cfg(all(test, feature = "native-blocking-wait"))]
    mod copy_clear_device_tests {
        use super::*;
        use fandhe_silicon_core::execution::Binding;

        const FILL_KERNEL: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            kernel void fill(device uint* a [[buffer(0)]],\n\
                            uint gid [[thread_position_in_grid]]) {\n\
                a[gid] = gid * 3 + 5;\n\
            }\n";

        const LEN: u64 = 64;

        fn new_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn rw() -> BufferUsage {
            BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        fn buffer_with(device: &MetalDevice, bytes: &[u8]) -> BufferHandle {
            let handle = device.allocate(bytes.len() as u64, rw()).expect("allocate");
            device.upload(&handle, 0, bytes).expect("upload");
            handle
        }

        fn ramp() -> Vec<u8> {
            (0..LEN as u8).collect()
        }

        fn read_all(device: &MetalDevice, handle: &BufferHandle) -> Vec<u8> {
            device
                .download_blocking(handle, 0, handle.size())
                .expect("download")
        }

        fn record_count(device: &MetalDevice, id: u64) -> Option<usize> {
            device.open.lock().get(&id).map(Vec::len)
        }

        fn submit_and_wait(device: &MetalDevice, encoder: CommandEncoder) {
            let token = device.submit(encoder, &[]).expect("submit");
            device.wait_blocking(token, None).expect("wait_blocking");
        }

        /// 試験専用。確定を遅らせる間の guard。落とすと必ず確定し、巻き戻りでも完了待ちで止まらない。
        struct HeldCommits<'a>(&'a MetalDevice);

        impl<'a> HeldCommits<'a> {
            fn new(device: &'a MetalDevice) -> Self {
                device.hold_commits();
                Self(device)
            }

            fn release(&self) {
                self.0.release_held_commits();
            }
        }

        impl Drop for HeldCommits<'_> {
            fn drop(&mut self) {
                self.0.release_held_commits();
            }
        }

        fn is_invalid(r: &Result<(), ContractError>) -> bool {
            matches!(r, Err(ContractError::InvalidArgument(_)))
        }

        /// CMD-61 のポインタ。コピーの後の読み戻しが、host で作った期待と全バイト一致する。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn copy_buffer_to_buffer_matches_the_cpu_reference() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, &src, 8, &dst, 16, 32)
                .expect("copy");
            submit_and_wait(&device, enc);
            let mut expected = vec![0xEE_u8; LEN as usize];
            expected[16..48].copy_from_slice(&ramp()[8..40]);
            assert_eq!(read_all(&device, &dst), expected);
            assert_eq!(read_all(&device, &src), ramp());
        }

        /// CMD-94 のポインタ。クリアの後は範囲の中だけ 0 で、範囲の外は元のまま。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn clear_buffer_zeroes_only_the_range() {
            let device = new_device();
            let buf = buffer_with(&device, &[0xEE; LEN as usize]);
            let mut enc = device.create_encoder();
            device.clear_buffer(&mut enc, &buf, 12, 20).expect("clear");
            submit_and_wait(&device, enc);
            let mut expected = vec![0xEE_u8; LEN as usize];
            expected[12..32].fill(0);
            assert_eq!(read_all(&device, &buf), expected);
        }

        /// 同じ記録先で dispatch の後に記録したコピーは、dispatch の出力を写す。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_copy_after_a_dispatch_in_the_same_encoder_sees_the_dispatch_output() {
            let device = new_device();
            let pipeline = device
                .create_pipeline(
                    PipelineInput::Msl {
                        source: FILL_KERNEL,
                        entry_point: "fill",
                    },
                    &BindingLayout::new(vec![0]),
                )
                .expect("create_pipeline");
            let a = buffer_with(&device, &[0; LEN as usize]);
            let b = buffer_with(&device, &[0xEE; LEN as usize]);
            let mut enc = device.create_encoder();
            device
                .dispatch(&mut enc, &pipeline, &[Binding::new(0, &a, 0)], [16, 1, 1])
                .expect("dispatch");
            device
                .copy_buffer_to_buffer(&mut enc, &a, 0, &b, 0, LEN)
                .expect("copy");
            submit_and_wait(&device, enc);
            let expected: Vec<u8> = (0..16_u32)
                .flat_map(|i| (i * 3 + 5).to_le_bytes())
                .collect();
            assert_eq!(read_all(&device, &a), expected);
            assert_eq!(read_all(&device, &b), expected);
        }

        /// コピーとクリアの結果は記録の順で決まる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn copy_and_clear_take_effect_in_record_order() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);

            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, 32)
                .expect("copy");
            device.clear_buffer(&mut enc, &dst, 0, 32).expect("clear");
            submit_and_wait(&device, enc);
            let mut expected = vec![0xEE_u8; LEN as usize];
            expected[0..32].fill(0);
            assert_eq!(read_all(&device, &dst), expected);

            let mut enc = device.create_encoder();
            device.clear_buffer(&mut enc, &dst, 0, 32).expect("clear");
            device
                .copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, 32)
                .expect("copy");
            submit_and_wait(&device, enc);
            let mut expected = vec![0xEE_u8; LEN as usize];
            expected[0..32].copy_from_slice(&ramp()[0..32]);
            expected[32..].fill(0xEE);
            assert_eq!(read_all(&device, &dst), expected);
        }

        /// 記録の時点の拒否はどれも記録先の件数を変えず、その後の正しい記録と投入が通る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn record_time_rejections_leave_the_encoder_usable() {
            let device = new_device();
            let other = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let weak_src = device
                .allocate(LEN, BufferUsage::STORAGE | BufferUsage::UPLOAD)
                .expect("allocate");
            let weak_dst = device
                .allocate(LEN, BufferUsage::STORAGE | BufferUsage::DOWNLOAD)
                .expect("allocate");
            let foreign = other.allocate(LEN, rw()).expect("allocate");
            let mut foreign_enc = other.create_encoder();

            let mut enc = device.create_encoder();
            let id = enc.__backend_id();
            assert_eq!(record_count(&device, id), Some(0));

            let r = device.copy_buffer_to_buffer(&mut enc, &src, 36, &dst, 0, 32);
            assert!(is_invalid(&r), "{r:?}");
            let r = device.copy_buffer_to_buffer(&mut enc, &src, u64::MAX - 3, &dst, 0, 8);
            assert!(is_invalid(&r), "{r:?}");
            let r = device.clear_buffer(&mut enc, &dst, u64::MAX - 3, 8);
            assert!(is_invalid(&r), "{r:?}");
            let r = device.copy_buffer_to_buffer(&mut enc, &src, 2, &dst, 0, 8);
            assert!(is_invalid(&r), "{r:?}");
            let r = device.copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, 6);
            assert!(is_invalid(&r), "{r:?}");
            let r = device.clear_buffer(&mut enc, &dst, 2, 8);
            assert!(is_invalid(&r), "{r:?}");
            let r = device.clear_buffer(&mut enc, &dst, 0, 6);
            assert!(is_invalid(&r), "{r:?}");
            let r = device.copy_buffer_to_buffer(&mut enc, &src, 0, &src, 32, 16);
            assert!(is_invalid(&r), "{r:?}");

            let r = device.copy_buffer_to_buffer(&mut enc, &weak_src, 0, &dst, 0, 16);
            match r {
                Err(ContractError::InvalidArgument(msg)) => {
                    assert!(msg.contains("copy_buffer_to_buffer"), "{msg}");
                    assert!(msg.contains("DOWNLOAD"), "{msg}");
                }
                other => panic!("{other:?}"),
            }
            let r = device.copy_buffer_to_buffer(&mut enc, &src, 0, &weak_dst, 0, 16);
            match r {
                Err(ContractError::InvalidArgument(msg)) => {
                    assert!(msg.contains("copy_buffer_to_buffer"), "{msg}");
                    assert!(msg.contains("UPLOAD"), "{msg}");
                }
                other => panic!("{other:?}"),
            }
            let r = device.clear_buffer(&mut enc, &weak_dst, 0, 16);
            match r {
                Err(ContractError::InvalidArgument(msg)) => {
                    assert!(msg.contains("clear_buffer"), "{msg}");
                    assert!(msg.contains("UPLOAD"), "{msg}");
                }
                other => panic!("{other:?}"),
            }

            let r = device.copy_buffer_to_buffer(&mut enc, &foreign, 0, &dst, 0, 16);
            assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{r:?}");
            let r = device.copy_buffer_to_buffer(&mut enc, &src, 0, &foreign, 0, 16);
            assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{r:?}");
            let r = device.clear_buffer(&mut enc, &foreign, 0, 16);
            assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{r:?}");

            let r = device.copy_buffer_to_buffer(&mut foreign_enc, &src, 0, &dst, 0, 16);
            assert!(is_invalid(&r), "{r:?}");
            let r = device.clear_buffer(&mut foreign_enc, &dst, 0, 16);
            assert!(is_invalid(&r), "{r:?}");

            assert_eq!(record_count(&device, id), Some(0));

            device
                .copy_buffer_to_buffer(&mut enc, &src, 8, &dst, 16, 16)
                .expect("copy");
            assert_eq!(record_count(&device, id), Some(1));
            submit_and_wait(&device, enc);
            let mut expected = vec![0xEE_u8; LEN as usize];
            expected[16..32].copy_from_slice(&ramp()[8..24]);
            assert_eq!(read_all(&device, &dst), expected);
            assert_eq!(read_all(&device, &src), ramp());
        }

        /// 長さ 0 のコピーとクリアは何も記録せず、内容も変えない。用途の無いバッファへのクリアは拒む。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn zero_length_records_nothing() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let bare = device
                .allocate(LEN, BufferUsage::empty())
                .expect("allocate");
            let mut enc = device.create_encoder();
            let id = enc.__backend_id();
            device
                .copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, 0)
                .expect("zero copy");
            device
                .clear_buffer(&mut enc, &dst, 0, 0)
                .expect("zero clear");
            assert_eq!(record_count(&device, id), Some(0));
            let r = device.clear_buffer(&mut enc, &bare, 0, 0);
            assert!(is_invalid(&r), "{r:?}");
            assert_eq!(record_count(&device, id), Some(0));
            submit_and_wait(&device, enc);
            assert_eq!(read_all(&device, &dst), vec![0xEE_u8; LEN as usize]);
            assert_eq!(read_all(&device, &src), ramp());
        }

        /// 記録の後・投入の前に解放したバッファがあると、投入は `InvalidArgument` で通し番号は進まない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_buffer_freed_before_submit_rejects_the_submit_and_enqueues_nothing() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, 16)
                .expect("copy");
            device.free(dst);
            let before = device.lock_submissions().next_sequence;
            let r = device.submit(enc, &[]);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            assert_eq!(device.lock_submissions().next_sequence, before);

            let target = buffer_with(&device, &[0xEE; LEN as usize]);
            let mut enc = device.create_encoder();
            device
                .clear_buffer(&mut enc, &target, 0, 16)
                .expect("clear");
            device.free(target);
            let r = device.submit(enc, &[]);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            assert_eq!(device.lock_submissions().next_sequence, before);
        }

        /// 投入の後・完了の前の解放は保留に置かれ、再利用の一覧へは回らず、完了の後に保留から外れる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn freeing_after_submit_defers_the_release_until_completion() {
            let device = new_device();
            let held = HeldCommits::new(&device);
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, 16)
                .expect("copy");
            let token = device.submit(enc, &[]).expect("submit");
            let pool_before = device.test_pool_len();
            device.free(src);
            device.free(dst);
            assert_eq!(device.test_pending_release_count(), 2);
            assert_eq!(device.test_pool_len(), pool_before);
            held.release();
            device.wait_blocking(token, None).expect("wait_blocking");
            assert_eq!(device.poll(token), CompletionState::Complete);
            assert_eq!(device.test_pending_release_count(), 0);
        }

        /// 束縛の値をその場で読んで書き換えるカーネル。前のコピー・クリアの結果が出力に出る。
        const IN_PLACE_KERNEL: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            kernel void in_place(device uint* a [[buffer(0)]],\n\
                                uint gid [[thread_position_in_grid]]) {\n\
                a[gid] = a[gid] * 2 + 1;\n\
            }\n";

        /// 使った投入が終わっていないバッファの読み書きを拒む文。
        const IN_USE: &str = "buffer is in use by an unfinished submission";

        /// コピー・クリアの投入が終わるまで、コピーの元と先・クリアの対象の読み書きは `IN_USE` で拒まれる。
        /// 完了の後は通り、拒まれた書き込みは内容に出ない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn reads_and_writes_of_copy_and_clear_buffers_are_rejected_until_completion() {
            let device = new_device();
            let held = HeldCommits::new(&device);
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let cleared = buffer_with(&device, &[0xEE; LEN as usize]);
            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, LEN)
                .expect("copy");
            device
                .clear_buffer(&mut enc, &cleared, 0, 32)
                .expect("clear");
            let token = device.submit(enc, &[]).expect("submit");
            let in_use = ContractError::InvalidArgument(IN_USE.into());
            for (name, buffer) in [("src", &src), ("dst", &dst), ("cleared", &cleared)] {
                assert_eq!(
                    device.upload(buffer, 0, &[0xFF; LEN as usize]),
                    Err(in_use.clone()),
                    "{name}"
                );
                assert_eq!(
                    device.download_blocking(buffer, 0, LEN),
                    Err(in_use.clone()),
                    "{name}"
                );
                type Downloads = Arc<Mutex<Vec<Result<Vec<u8>, ContractError>>>>;
                let seen: Downloads = Arc::new(Mutex::new(Vec::new()));
                let sink = Arc::clone(&seen);
                device.download_async(
                    buffer,
                    0,
                    LEN,
                    Box::new(move |result| sink.lock().expect("lock").push(result)),
                );
                assert_eq!(*seen.lock().expect("lock"), [Err(in_use.clone())], "{name}");
            }
            held.release();
            device.wait_blocking(token, None).expect("wait_blocking");
            assert_eq!(read_all(&device, &src), ramp());
            assert_eq!(read_all(&device, &dst), ramp());
            let mut expected = vec![0xEE_u8; LEN as usize];
            expected[..32].fill(0);
            assert_eq!(read_all(&device, &cleared), expected);
            for buffer in [&src, &dst, &cleared] {
                device
                    .upload(buffer, 0, &[0xAB; LEN as usize])
                    .expect("upload");
                assert_eq!(read_all(&device, buffer), vec![0xAB; LEN as usize]);
            }
        }

        /// 同じ記録先でコピー・クリアの後に記録した dispatch は、写した値と 0 埋めの後の値を読む。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_dispatch_after_a_copy_and_a_clear_in_the_same_encoder_sees_their_results() {
            let device = new_device();
            let pipeline = device
                .create_pipeline(
                    PipelineInput::Msl {
                        source: IN_PLACE_KERNEL,
                        entry_point: "in_place",
                    },
                    &BindingLayout::new(vec![0]),
                )
                .expect("create_pipeline");
            let words: Vec<u32> = (0..16).map(|i| i + 100).collect();
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            let src = buffer_with(&device, &bytes);
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, LEN)
                .expect("copy");
            device.clear_buffer(&mut enc, &dst, 0, 16).expect("clear");
            device
                .dispatch(&mut enc, &pipeline, &[Binding::new(0, &dst, 0)], [16, 1, 1])
                .expect("dispatch");
            submit_and_wait(&device, enc);
            let expected: Vec<u8> = words
                .iter()
                .enumerate()
                .map(|(i, w)| if i < 4 { 0 } else { *w })
                .flat_map(|w| (w * 2 + 1).to_le_bytes())
                .collect();
            assert_eq!(read_all(&device, &dst), expected);
            assert_eq!(read_all(&device, &src), bytes);
        }

        /// コピー・クリアを含む 2 つの記録先を `submit_many` が渡した順に流す。印は 1 つで、通し番号は 1 つだけ進む。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn submit_many_runs_copies_and_clears_in_the_given_order() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let mid = buffer_with(&device, &[0xEE; LEN as usize]);
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let mut first = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut first, &src, 0, &mid, 0, LEN)
                .expect("copy");
            let mut second = device.create_encoder();
            device
                .clear_buffer(&mut second, &mid, 0, 16)
                .expect("clear");
            device
                .copy_buffer_to_buffer(&mut second, &mid, 0, &dst, 0, 48)
                .expect("copy");
            let before = device.lock_submissions().next_sequence;
            let token = device
                .submit_many(vec![first, second], &[], &[])
                .expect("submit_many");
            assert_eq!(device.lock_submissions().next_sequence, before + 1);
            device.wait_blocking(token, None).expect("wait_blocking");
            let mut expected_mid = ramp();
            expected_mid[..16].fill(0);
            assert_eq!(read_all(&device, &mid), expected_mid);
            let mut expected_dst = expected_mid;
            expected_dst[48..].fill(0xEE);
            assert_eq!(read_all(&device, &dst), expected_dst);
            assert_eq!(read_all(&device, &src), ramp());
        }

        /// `submit_many` の記録先のどちらかに解放済みのバッファが 1 件でもあると、全体が `InvalidArgument` で、
        /// 何も流れず、通し番号も進まない。もう片方の記録先のバッファは使用中にならない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn submit_many_with_one_freed_buffer_enqueues_nothing() {
            for freed_first in [true, false] {
                let device = new_device();
                let src = buffer_with(&device, &ramp());
                let dst = buffer_with(&device, &[0xEE; LEN as usize]);
                let freed = buffer_with(&device, &[0xEE; LEN as usize]);
                let mut alive = device.create_encoder();
                device
                    .copy_buffer_to_buffer(&mut alive, &src, 0, &dst, 0, LEN)
                    .expect("copy");
                let mut broken = device.create_encoder();
                device
                    .clear_buffer(&mut broken, &freed, 0, 16)
                    .expect("clear");
                device.free(freed);
                let before = device.lock_submissions().next_sequence;
                let commands = if freed_first {
                    vec![broken, alive]
                } else {
                    vec![alive, broken]
                };
                let r = device.submit_many(commands, &[], &[]);
                assert!(
                    matches!(r, Err(ContractError::InvalidArgument(_))),
                    "{freed_first}: {r:?}"
                );
                assert_eq!(device.lock_submissions().next_sequence, before);
                assert_eq!(read_all(&device, &dst), vec![0xEE; LEN as usize]);
                device
                    .upload(&src, 0, &[0xAB; LEN as usize])
                    .expect("upload");
                device
                    .upload(&dst, 0, &[0xAB; LEN as usize])
                    .expect("upload");
            }
        }

        /// 試験専用。確定していないコマンドバッファの持ち主。落とすと必ず確定し、device の破棄の完了待ちが戻らなくなるのを避ける。
        struct Uncommitted(Vec<CommandBuffer>);

        impl Drop for Uncommitted {
            fn drop(&mut self) {
                for buffer in &self.0 {
                    buffer.commit();
                }
            }
        }

        /// `src` の全体を 2 つの先へ写す投入を 2 つ作り、2 つ目だけを確定して終わらせる。
        ///
        /// 1 つ目は確定せずに返すので、先の番号が終わっておらず、後の番号が終わっている。
        fn finish_only_the_second_reader(
            device: &MetalDevice,
            src: &BufferHandle,
            first_dst: &BufferHandle,
            second_dst: &BufferHandle,
        ) -> (Uncommitted, SubmitToken) {
            let copy_to = |dst: &BufferHandle| {
                let mut enc = device.create_encoder();
                device
                    .copy_buffer_to_buffer(&mut enc, src, 0, dst, 0, LEN)
                    .expect("copy");
                device.submit(enc, &[]).expect("submit")
            };
            device.hold_commits();
            let first = copy_to(first_dst);
            // 溜めたコマンドバッファを確定せずに取り出す。以後の投入はその場で確定される。
            let uncommitted = Uncommitted(
                device
                    .commit_hold
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take()
                    .expect("held commits"),
            );
            assert_eq!(uncommitted.0.len(), 1);
            let second = copy_to(second_dst);
            device
                .wait_blocking(second, Some(std::time::Duration::from_secs(5)))
                .expect("wait_blocking");
            assert_eq!(device.poll(second), CompletionState::Complete);
            assert_eq!(device.poll(first), CompletionState::Pending);
            (uncommitted, first)
        }

        /// 同じバッファを読む 2 つの投入のうち後の 1 つだけが終わっている間、そのバッファの読み書きは拒まれ、内容は変わらない。
        /// 終わった投入だけが使ったバッファは、その間も読める。先の投入も終わると、全部の読み書きが通る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_buffer_read_by_an_unfinished_earlier_submission_rejects_reads_and_writes() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let first_dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let second_dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let (uncommitted, first) =
                finish_only_the_second_reader(&device, &src, &first_dst, &second_dst);
            let in_use = ContractError::InvalidArgument(IN_USE.into());
            assert_eq!(
                device.upload(&src, 0, &[0xFF; LEN as usize]),
                Err(in_use.clone())
            );
            assert_eq!(device.download_blocking(&src, 0, LEN), Err(in_use));
            assert_eq!(read_all(&device, &second_dst), ramp());
            drop(uncommitted);
            device.wait_blocking(first, None).expect("wait_blocking");
            assert_eq!(read_all(&device, &first_dst), ramp());
            assert_eq!(read_all(&device, &src), ramp());
            device
                .upload(&src, 0, &[0xFF; LEN as usize])
                .expect("upload");
            assert_eq!(read_all(&device, &src), vec![0xFF; LEN as usize]);
        }

        /// 同じバッファを読む 2 つの投入のうち後の 1 つだけが終わっている間の `free` は保留に置かれ、再利用の一覧へ回らない。
        /// 終わった投入だけが使ったバッファの `free` は保留されない。先の投入も終わると保留から外れて一覧へ回り、
        /// 先の投入が写した先は元の内容と一致する。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn freeing_a_buffer_read_by_an_unfinished_earlier_submission_is_deferred() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let first_dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let second_dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let pool_before = device.test_pool_len();
            let (uncommitted, first) =
                finish_only_the_second_reader(&device, &src, &first_dst, &second_dst);
            device.free(src);
            assert_eq!(device.test_pending_release_count(), 1);
            assert_eq!(device.test_pool_len(), pool_before);
            device.free(second_dst);
            assert_eq!(device.test_pending_release_count(), 1);
            assert_eq!(device.test_pool_len(), pool_before + 1);
            assert_eq!(device.poll(first), CompletionState::Pending);
            assert_eq!(device.test_pending_release_count(), 1);
            drop(uncommitted);
            device.wait_blocking(first, None).expect("wait_blocking");
            assert_eq!(device.poll(first), CompletionState::Complete);
            assert_eq!(device.test_pending_release_count(), 0);
            assert_eq!(device.test_pool_len(), pool_before + 2);
            assert_eq!(read_all(&device, &first_dst), ramp());
        }
    }

    /// 試験用の門の device の要る試験（TASK-319 の 2/4）。具体型の device の `fault_hooks` の口から門を仕込み、
    /// 門で止めた投入の状態・門の開け・上限・device の破棄での開けを照らす。`wait_blocking` には 5 秒の期限（`WAIT_LIMIT`）を渡す。
    /// device の破棄の完了待ちは期限を持たない。門の 500 ms は見張りが眠る時間で、待ちの期限ではない。
    #[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
    mod gate_device_tests {
        use super::super::GATE_EXPIRY;
        use super::*;
        use fandhe_silicon_core::fault::{HookFault, inject};
        use std::time::{Duration, Instant};

        const LEN: u64 = 64;
        const WAIT_LIMIT: Duration = Duration::from_secs(5);

        fn new_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn rw() -> BufferUsage {
            BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        fn buffer_with(device: &MetalDevice, bytes: &[u8]) -> BufferHandle {
            let handle = device.allocate(bytes.len() as u64, rw()).expect("allocate");
            device.upload(&handle, 0, bytes).expect("upload");
            handle
        }

        fn ramp() -> Vec<u8> {
            (0..LEN as u8).collect()
        }

        /// `src` の全体を `dst` へ写す記録を 1 つ持つ投入を流す。
        fn submit_copy(
            device: &MetalDevice,
            src: &BufferHandle,
            dst: &BufferHandle,
        ) -> SubmitToken {
            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, src, 0, dst, 0, LEN)
                .expect("copy");
            device.submit(enc, &[]).expect("submit")
        }

        fn arm(device: &MetalDevice) {
            assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
        }

        fn open(device: &MetalDevice) {
            assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
        }

        /// 門で止めた投入は開けるまで `Pending` で、書き先は使用中として読めない。開けると完了し、書き先が元と一致する。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_gated_submission_stays_pending_until_the_gate_opens() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            arm(&device);
            let started = Instant::now();
            let token = submit_copy(&device, &src, &dst);
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(device.poll(token), CompletionState::Pending);
            assert!(matches!(
                device.download_blocking(&dst, 0, LEN),
                Err(ContractError::InvalidArgument(_))
            ));
            assert!(started.elapsed() < GATE_EXPIRY / 2);
            open(&device);
            open(&device);
            assert_eq!(device.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));
            assert_eq!(device.poll(token), CompletionState::Complete);
            assert_eq!(
                device.download_blocking(&dst, 0, LEN).expect("download"),
                ramp()
            );
        }

        /// 開けない門は、積んでから上限が過ぎると開き、投入が完了する。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_closed_gate_opens_after_the_expiry() {
            let device = new_device();
            arm(&device);
            let started = Instant::now();
            let token = device.submit(device.create_encoder(), &[]).expect("submit");
            assert_eq!(device.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));
            let elapsed = started.elapsed();
            assert!(elapsed >= GATE_EXPIRY, "{elapsed:?}");
            assert!(elapsed < WAIT_LIMIT, "{elapsed:?}");
        }

        /// 投入の前に開けた仕込みは外れ、次の投入は止まらない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn opening_before_the_submit_leaves_it_ungated() {
            let device = new_device();
            arm(&device);
            open(&device);
            let started = Instant::now();
            let token = device.submit(device.create_encoder(), &[]).expect("submit");
            assert_eq!(device.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));
            assert!(started.elapsed() < GATE_EXPIRY / 2);
        }

        /// 拒まれた投入は仕込みを外さず、次に確定する投入が止まる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_rejected_submit_keeps_the_arming() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            arm(&device);
            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, LEN)
                .expect("copy");
            device.free(src);
            assert!(matches!(
                device.submit(enc, &[]),
                Err(ContractError::InvalidArgument(_))
            ));
            let started = Instant::now();
            let token = device.submit(device.create_encoder(), &[]).expect("submit");
            assert_eq!(device.poll(token), CompletionState::Pending);
            assert!(started.elapsed() < GATE_EXPIRY / 2);
            open(&device);
            assert_eq!(device.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));
        }

        /// device の `Drop` は積んだ門を開けてから待つので、上限を待たずに戻る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dropping_the_device_opens_the_gate_first() {
            let device = new_device();
            arm(&device);
            let token = device.submit(device.create_encoder(), &[]).expect("submit");
            assert_eq!(device.poll(token), CompletionState::Pending);
            let started = Instant::now();
            drop(device);
            assert!(started.elapsed() < GATE_EXPIRY / 2);
        }

        /// `Device::destroy` も積んだ門を開けてから待つので、上限を待たずに戻る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn destroying_the_device_opens_the_gate_first() {
            let device = new_device();
            arm(&device);
            let token = device.submit(device.create_encoder(), &[]).expect("submit");
            assert_eq!(device.poll(token), CompletionState::Pending);
            let started = Instant::now();
            Device::destroy(Box::new(device));
            assert!(started.elapsed() < GATE_EXPIRY / 2);
        }
    }

    /// 門で止めた投入が参照するバッファの `free` の遅延解放の device の要る試験（TASK-319 の 3/4）。
    /// 遅延解放の件数・再利用の一覧の件数・slot・読み戻しを照らす。`wait_blocking` に渡す期限と、コマンドバッファの状態を見る周回の期限は、
    /// どちらも 5 秒（`WAIT_LIMIT`）。device の破棄の完了待ちは期限を持たない。門の 500 ms は見張りが眠る時間で、待ちの期限ではない。
    #[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
    mod pending_release_device_tests {
        use super::super::GATE_EXPIRY;
        use super::*;
        use fandhe_silicon_core::fault::{HookFault, inject};
        use std::time::{Duration, Instant};

        const LEN: u64 = 64;
        const WAIT_LIMIT: Duration = Duration::from_secs(5);

        fn new_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn rw() -> BufferUsage {
            BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        fn buffer_with(device: &MetalDevice, bytes: &[u8]) -> BufferHandle {
            let handle = device.allocate(bytes.len() as u64, rw()).expect("allocate");
            device.upload(&handle, 0, bytes).expect("upload");
            handle
        }

        fn ramp() -> Vec<u8> {
            (0..LEN as u8).collect()
        }

        /// 門を仕込み、`src` の全体を `dst` へ写す投入を流す。
        fn gated_copy(device: &MetalDevice, src: &BufferHandle, dst: &BufferHandle) -> SubmitToken {
            assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, src, 0, dst, 0, LEN)
                .expect("copy");
            device.submit(enc, &[]).expect("submit")
        }

        fn open(device: &MetalDevice) {
            assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
        }

        // MEM-8
        /// 門で止めた投入が読むバッファを `free` すると、遅延解放の件数が 1 になり、slot は再利用されない。
        /// 門を開けて完了を待つ回収の後は 0 になり、書き先が CPU の参照と一致し、同じ長さの確保がその slot を 0 埋めで返す。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn freeing_a_buffer_of_a_gated_copy_defers_its_release_until_reclaim() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let src_slot = device.test_slot_of(&src).expect("slot");
            let pool_before = device.test_pool_len();
            let started = Instant::now();
            let token = gated_copy(&device, &src, &dst);
            device.free(src);
            assert_eq!(device.test_pending_release_count(), 1);
            assert_eq!(device.test_pool_len(), pool_before);
            let other = device.allocate(LEN, rw()).expect("allocate");
            assert_ne!(device.test_slot_of(&other), Some(src_slot));
            assert_eq!(device.test_pending_release_count(), 1);
            assert_eq!(device.poll(token), CompletionState::Pending);
            assert!(started.elapsed() < GATE_EXPIRY / 2);
            open(&device);
            assert_eq!(device.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));
            assert_eq!(device.test_pending_release_count(), 0);
            assert_eq!(device.test_pool_len(), pool_before + 1);
            assert_eq!(
                device.download_blocking(&dst, 0, LEN).expect("download"),
                ramp()
            );
            let reused = device.allocate(LEN, rw()).expect("allocate");
            assert_eq!(device.test_slot_of(&reused), Some(src_slot));
            assert_eq!(
                device.download_blocking(&reused, 0, LEN).expect("download"),
                vec![0u8; LEN as usize]
            );
        }

        // MEM-8
        /// 表から外したバッファは、投入の command buffer が完了しても、回収の点を通るまで一覧に残り、再利用の一覧に入らない。
        /// 回収の点の `poll` で一覧から外れ、再利用の一覧に入る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn the_pending_list_decides_when_a_freed_buffer_returns_to_the_pool() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let pool_before = device.test_pool_len();
            let started = Instant::now();
            let token = gated_copy(&device, &src, &dst);
            device.free(src);
            assert_eq!(device.test_pending_release_count(), 1);
            assert!(started.elapsed() < GATE_EXPIRY / 2);
            open(&device);
            let group = device
                .lock_submissions()
                .pending
                .values()
                .next_back()
                .expect("pending group")
                .clone();
            let deadline = Instant::now() + WAIT_LIMIT;
            while !group
                .iter()
                .all(|buffer| buffer.status() == MTLCommandBufferStatus::Completed)
            {
                assert!(
                    Instant::now() < deadline,
                    "command buffers did not complete"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(device.test_pending_release_count(), 1);
            assert_eq!(device.test_pool_len(), pool_before);
            assert_eq!(device.poll(token), CompletionState::Complete);
            assert_eq!(device.test_pending_release_count(), 0);
            assert_eq!(device.test_pool_len(), pool_before + 1);
            assert_eq!(
                device.download_blocking(&dst, 0, LEN).expect("download"),
                ramp()
            );
        }
    }

    /// ロストの後の解放の保留の回収の device の要る試験（TASK-322）。門で止めた投入が参照するバッファを `free` して保留にし、
    /// 模擬のロストの後に、ロストの前の印の `poll`・`poll_ex` が `Lost` のまま保留を回収することを照らす。
    /// 回収の点は、ロストの前の印の `poll`・`poll_ex`。経過の照らしは、門の上限（`GATE_EXPIRY`）の半分。
    /// ロストの後に `free` したバッファが保留に積まれ、同じ点で回収されることも照らす。
    #[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
    mod lost_reclaim_device_tests {
        use super::super::GATE_EXPIRY;
        use super::*;
        use fandhe_silicon_core::fault::{HookFault, inject};
        use std::time::{Duration, Instant};

        const LEN: u64 = 64;
        const RECLAIM_LIMIT: Duration = Duration::from_secs(5);

        fn new_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn rw() -> BufferUsage {
            BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        /// 門を仕込んで `src` から `dst` へ写す投入を流し、`src` を `free` して解放の保留にする。
        /// 戻す印はロストの前に払い出したもの。
        fn gated_copy_and_free_source(device: &MetalDevice) -> (SubmitToken, BufferHandle) {
            let src = device.allocate(LEN, rw()).expect("allocate");
            let dst = device.allocate(LEN, rw()).expect("allocate");
            assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, LEN)
                .expect("copy");
            let token = device.submit(enc, &[]).expect("submit");
            device.free(src);
            (token, dst)
        }

        fn lose(device: &MetalDevice) {
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown),
            )
            .expect("loss");
        }

        /// 保留が 0 になるまで `step` を呼ぶ（呼ぶたびに回収の点を通る）。期限までに 0 にならなければ失敗。
        fn reclaim_until_empty(device: &MetalDevice, mut step: impl FnMut()) {
            let deadline = Instant::now() + RECLAIM_LIMIT;
            while device.test_pending_release_count() != 0 {
                assert!(Instant::now() < deadline, "the backlog was not reclaimed");
                step();
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        /// ロストの前に保留したバッファは、門を開けたあとのロストの前の印の `poll` で回収され、`poll` は `Lost` のまま。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn poll_reclaims_the_backlog_after_the_loss_and_still_returns_lost() {
            let device = new_device();
            let started = Instant::now();
            let (token, _dst) = gated_copy_and_free_source(&device);
            assert_eq!(device.pending_release_count(), Some(1));
            lose(&device);
            // 門は `GATE_EXPIRY` で開くので、閉じている間に照らし終えたことを経過で確かめる（眠らない）。
            assert!(started.elapsed() < GATE_EXPIRY / 2);
            assert_eq!(device.poll(token), CompletionState::Lost);
            // 門が閉じている間は投入が終わっていないので、回収されない。
            assert_eq!(device.pending_release_count(), Some(1));
            assert!(started.elapsed() < GATE_EXPIRY / 2);
            assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
            reclaim_until_empty(&device, || {
                assert_eq!(device.poll(token), CompletionState::Lost);
            });
            assert_eq!(device.pending_release_count(), Some(0));
        }

        /// ロストの後に `free` したバッファも保留に積まれ、門を開けたあとのロストの前の印の `poll` で回収される。
        /// `free` はロストの前のハンドルを払い出しの世代で照らし、投入が未完了なら保留に積む。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_buffer_freed_after_the_loss_stays_held_until_the_gated_copy_completes() {
            let device = new_device();
            let src = device.allocate(LEN, rw()).expect("allocate");
            let dst = device.allocate(LEN, rw()).expect("allocate");
            let started = Instant::now();
            assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, LEN)
                .expect("copy");
            let token = device.submit(enc, &[]).expect("submit");
            assert_eq!(device.pending_release_count(), Some(0));
            lose(&device);
            device.free(src);
            assert_eq!(device.pending_release_count(), Some(1));
            assert_eq!(device.poll(token), CompletionState::Lost);
            assert_eq!(device.pending_release_count(), Some(1));
            assert!(started.elapsed() < GATE_EXPIRY / 2);
            assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
            reclaim_until_empty(&device, || {
                assert_eq!(device.poll(token), CompletionState::Lost);
            });
            assert_eq!(device.pending_release_count(), Some(0));
        }

        /// `poll_ex` も同じ。ロストの後は `Lost` のまま、保留を回収する。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn poll_ex_reclaims_the_backlog_after_the_loss_and_still_returns_lost() {
            let device = new_device();
            let started = Instant::now();
            let (token, _dst) = gated_copy_and_free_source(&device);
            assert_eq!(device.pending_release_count(), Some(1));
            lose(&device);
            assert!(started.elapsed() < GATE_EXPIRY / 2);
            assert_eq!(device.poll_ex(token), CompletionStateEx::Lost);
            assert_eq!(device.pending_release_count(), Some(1));
            assert!(started.elapsed() < GATE_EXPIRY / 2);
            assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
            reclaim_until_empty(&device, || {
                assert_eq!(device.poll_ex(token), CompletionStateEx::Lost);
            });
            assert_eq!(device.pending_release_count(), Some(0));
        }
    }

    /// 門で止めた投入に使ったバッファの解放の保留が待ちの `Timeout` と `poll_ex` の後も続くことと、dispatch を記録した記録先を
    /// 投入せずに捨てたときの開いている記録先の数の device の要る試験（TASK-321）。
    /// 時間の流れは、門を仕込む前に `started` を取り、`wait_blocking` の期限 100 ms が過ぎた後の照らしを `GATE_EXPIRY`（500 ms）の
    /// 半分（250 ms）より前に終える。門が閉じたままであることは `poll_ex` の `Pending` が示す。眠らない。
    #[cfg(all(test, feature = "native-blocking-wait"))]
    mod submission_state_device_tests {
        #[cfg(feature = "fault-injection")]
        use super::super::GATE_EXPIRY;
        use super::*;
        use fandhe_silicon_core::execution::Binding;
        #[cfg(feature = "fault-injection")]
        use fandhe_silicon_core::fault::{HookFault, inject};
        use std::time::Duration;
        #[cfg(feature = "fault-injection")]
        use std::time::Instant;

        #[cfg(feature = "fault-injection")]
        const LEN: u64 = 64;
        const WAIT_LIMIT: Duration = Duration::from_secs(5);

        /// 各スレッドが `out[tid]` に 7 を書く。
        const FILL: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            kernel void fill(device uint* out [[buffer(0)]], uint tid [[thread_position_in_grid]]) {\n\
                out[tid] = 7u;\n\
            }\n";

        fn new_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn rw() -> BufferUsage {
            BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        #[cfg(feature = "fault-injection")]
        fn ramp() -> Vec<u8> {
            (0..LEN as u8).collect()
        }

        fn words_of(device: &MetalDevice, handle: &BufferHandle) -> Vec<u32> {
            let bytes = device
                .download_blocking(handle, 0, handle.size())
                .expect("download");
            let (chunks, rest) = bytes.as_chunks::<4>();
            assert!(rest.is_empty());
            chunks.iter().map(|w| u32::from_le_bytes(*w)).collect()
        }

        /// 4 語に 7 を書く dispatch を `encoder` に記録する。
        fn record_fill(
            device: &MetalDevice,
            encoder: &mut CommandEncoder,
            pipeline: &PipelineHandle,
            out: &BufferHandle,
        ) {
            device
                .dispatch_ex(
                    encoder,
                    pipeline,
                    &[Binding::new(0, out, 0)],
                    &[],
                    [1, 1, 1],
                    [4, 1, 1],
                    &[],
                )
                .expect("dispatch_ex");
        }

        // MEM-19・MEM-22
        /// 門で止めたコピーの元を `free` すると保留は 1 になり、期限 100 ms の `wait_blocking` が `Timeout` を返した後も、
        /// `poll_ex` が `Pending` を返した後も 1 のままで解放されない。門を開けた後は `poll` で回収して保留が 0 になり、
        /// `poll` は `Complete` を返し、コピーの先は元の内容になる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        #[cfg(feature = "fault-injection")]
        fn a_timeout_keeps_the_freed_source_of_a_gated_copy_held() {
            let device = new_device();
            let src = device.allocate(LEN, rw()).expect("allocate");
            let dst = device.allocate(LEN, rw()).expect("allocate");
            device.upload(&src, 0, &ramp()).expect("upload");
            assert_eq!(device.pending_release_count(), Some(0));
            let started = Instant::now();
            assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, LEN)
                .expect("copy");
            let token = device.submit(enc, &[]).expect("submit");
            device.free(src);
            assert_eq!(device.pending_release_count(), Some(1));
            let waited = Instant::now();
            assert_eq!(
                device.wait_blocking(token, Some(Duration::from_millis(100))),
                Err(ContractError::Timeout)
            );
            assert!(waited.elapsed() >= Duration::from_millis(100));
            assert_eq!(device.pending_release_count(), Some(1));
            assert_eq!(device.poll_ex(token), CompletionStateEx::Pending);
            assert_eq!(device.pending_release_count(), Some(1));
            // 経過は約 100 ms で、門の上限 500 ms の半分より前。門が閉じている間に照らし終えた。
            assert!(started.elapsed() < GATE_EXPIRY / 2);
            assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
            // 門を開けた後は `poll` が回収の点になる。毎回 `Pending` か `Complete` で、保留が 0 になるまで回す。
            let deadline = Instant::now() + WAIT_LIMIT;
            while device.pending_release_count() != Some(0) {
                assert!(Instant::now() < deadline, "the backlog was not reclaimed");
                let state = device.poll(token);
                assert!(
                    matches!(state, CompletionState::Pending | CompletionState::Complete),
                    "{state:?}"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(device.poll(token), CompletionState::Complete);
            assert_eq!(device.pending_release_count(), Some(0));
            assert_eq!(
                device.download_blocking(&dst, 0, LEN).expect("download"),
                ramp()
            );
        }

        // MEM-24
        /// dispatch を記録した記録先を投入せずに捨てると、開いている数は 0 → 1 → 0 で、投入の回数と解放の保留の数は変わらず、
        /// 出力は書かれない。同じ dispatch を記録した別の記録先を投入すると出力が書かれ、投入の回数は 1 増える。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dropping_an_encoder_with_a_recorded_dispatch_submits_and_runs_nothing() {
            let device = new_device();
            let pipeline = device
                .create_pipeline(
                    PipelineInput::Msl {
                        source: FILL,
                        entry_point: "fill",
                    },
                    &BindingLayout::new(vec![0]),
                )
                .expect("create_pipeline");
            let out = device.allocate(16, rw()).expect("allocate");
            device.upload(&out, 0, &[0; 16]).expect("upload");
            let submitted = device.test_submitted_count();
            assert_eq!(device.test_open_encoder_count(), 0);
            let mut dropped = device.create_encoder();
            record_fill(&device, &mut dropped, &pipeline, &out);
            assert_eq!(device.test_open_encoder_count(), 1);
            assert_eq!(words_of(&device, &out), vec![0; 4]);
            drop(dropped);
            assert_eq!(device.test_open_encoder_count(), 0);
            assert_eq!(device.test_submitted_count(), submitted);
            assert_eq!(device.pending_release_count(), Some(0));
            let token = device.submit(device.create_encoder(), &[]).expect("submit");
            assert_eq!(device.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));
            assert_eq!(words_of(&device, &out), vec![0; 4]);
            let mut kept = device.create_encoder();
            record_fill(&device, &mut kept, &pipeline, &out);
            let token = device.submit(kept, &[]).expect("submit");
            assert_eq!(device.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));
            assert_eq!(words_of(&device, &out), vec![7; 4]);
            assert_eq!(device.test_submitted_count(), submitted + 2);
            assert_eq!(device.test_open_encoder_count(), 0);
        }
    }

    /// `wait_blocking` の device の要る試験（TASK-594 の 2/3）。具体型の device の `fault_hooks` の口から門を仕込み、
    /// 門で止めた投入の期限付きの待ち・期限なしの待ち・返していない番号・待つ前の照らしの順を照らす。
    /// 期限を持たない待ちは、門の見張りが開けるまでに戻る。
    #[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
    mod wait_device_tests {
        use super::super::{GATE_EXPIRY, unissued_wait_error};
        use super::*;
        use fandhe_silicon_core::fault::{HookFault, inject};
        use std::time::{Duration, Instant};

        const LEN: u64 = 64;
        const WAIT_LIMIT: Duration = Duration::from_secs(5);

        fn new_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn rw() -> BufferUsage {
            BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        fn buffer_with(device: &MetalDevice, bytes: &[u8]) -> BufferHandle {
            let handle = device.allocate(bytes.len() as u64, rw()).expect("allocate");
            device.upload(&handle, 0, bytes).expect("upload");
            handle
        }

        fn ramp() -> Vec<u8> {
            (0..LEN as u8).collect()
        }

        /// `src` の全体を `dst` へ写す記録を 1 つ持つ投入を流す。
        fn submit_copy(
            device: &MetalDevice,
            src: &BufferHandle,
            dst: &BufferHandle,
        ) -> SubmitToken {
            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, src, 0, dst, 0, LEN)
                .expect("copy");
            device.submit(enc, &[]).expect("submit")
        }

        fn arm(device: &MetalDevice) {
            assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
        }

        fn open(device: &MetalDevice) {
            assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
        }

        /// `poll` が `Complete` を返すまで 1 ms ごとに確かめる。`WAIT_LIMIT` を過ぎたら落とす。
        fn poll_until_complete(device: &MetalDevice, token: SubmitToken) {
            let started = Instant::now();
            while device.poll(token) != CompletionState::Complete {
                assert!(
                    started.elapsed() < WAIT_LIMIT,
                    "poll did not reach Complete"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        /// 投入の表の (次に払い出す番号, 投入済みの件数)。
        fn table_of(device: &MetalDevice) -> (u64, usize) {
            let subs = device.lock_submissions();
            (subs.next_sequence, subs.pending.len())
        }

        // CMD-41
        /// 門で止めたコピーに 100 ms の期限で待つと `Timeout` で、`poll` は `Pending`。門を開けると `poll` が
        /// `Complete` になり、書き先が書き元と一致する。かかった時間は出力するだけで照らさない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_gated_copy_times_out_and_completes_after_the_gate_opens() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            arm(&device);
            let started = Instant::now();
            let token = submit_copy(&device, &src, &dst);
            let waited = Instant::now();
            assert_eq!(
                device.wait_blocking(token, Some(Duration::from_millis(100))),
                Err(ContractError::Timeout)
            );
            println!(
                "wait_blocking returned Timeout after {:?}",
                waited.elapsed()
            );
            assert_eq!(device.poll(token), CompletionState::Pending);
            assert!(started.elapsed() < GATE_EXPIRY / 2);
            open(&device);
            poll_until_complete(&device, token);
            assert_eq!(
                device.download_blocking(&dst, 0, LEN).expect("download"),
                ramp()
            );
        }

        /// 門で止めたコピーを期限なしで待つと、門の見張りが開けた後に `Ok(())` で戻り、`poll` は `Complete`。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_wait_without_a_limit_returns_after_the_gate_expires() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            arm(&device);
            let token = submit_copy(&device, &src, &dst);
            assert_eq!(device.wait_blocking(token, None), Ok(()));
            assert_eq!(device.poll(token), CompletionState::Complete);
            assert_eq!(
                device.download_blocking(&dst, 0, LEN).expect("download"),
                ramp()
            );
        }

        /// 時刻に足せない大きさの期限でも、門で止めたコピーは門の見張りが開けた後に `Ok(())` で戻る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_limit_too_large_to_add_waits_until_completion() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            arm(&device);
            let token = submit_copy(&device, &src, &dst);
            assert_eq!(device.wait_blocking(token, Some(Duration::MAX)), Ok(()));
            assert_eq!(device.poll(token), CompletionState::Complete);
        }

        /// 完了したコピーは、期限なしでも期限 0 でも `Ok(())` で、`poll` は `Complete`。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_completed_copy_waits_ok_with_and_without_a_limit() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            let token = submit_copy(&device, &src, &dst);
            assert_eq!(device.wait_blocking(token, None), Ok(()));
            assert_eq!(device.wait_blocking(token, Some(Duration::ZERO)), Ok(()));
            assert_eq!(device.poll(token), CompletionState::Complete);
        }

        // CMD-82
        /// 返していない番号（0・最後の番号 + 1・`u64::MAX`）は、どの期限でも待たずに `InvalidArgument` を返し、
        /// 投入の表を変えない。門で止めた投入があっても同じ。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn unissued_sequences_are_rejected_without_waiting() {
            let device = new_device();
            let src = buffer_with(&device, &ramp());
            let dst = buffer_with(&device, &[0xEE; LEN as usize]);
            arm(&device);
            let started = Instant::now();
            let issued = submit_copy(&device, &src, &dst);
            let before = table_of(&device);
            for sequence in [0, issued.sequence + 1, u64::MAX] {
                let forged = SubmitToken::__backend_new(
                    issued.generation,
                    sequence,
                    issued.__backend_device_id(),
                );
                for timeout in [None, Some(Duration::ZERO), Some(WAIT_LIMIT)] {
                    let waited = Instant::now();
                    assert_eq!(
                        device.wait_blocking(forged, timeout),
                        Err(unissued_wait_error(sequence, issued.sequence)),
                        "{sequence} {timeout:?}"
                    );
                    assert!(waited.elapsed() < Duration::from_secs(1));
                }
            }
            assert_eq!(table_of(&device), before);
            assert_eq!(device.poll(issued), CompletionState::Pending);
            assert!(started.elapsed() < GATE_EXPIRY / 2);
            open(&device);
            assert_eq!(device.wait_blocking(issued, Some(WAIT_LIMIT)), Ok(()));
        }

        /// 待つ前の照らしは、ロスト、印の持ち主、返していない番号の順。別 device の印は番号によらず
        /// `DeviceMismatch`、ロストの後は返していない番号でも呼んだ時点の世代の `DeviceLost`。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn the_pre_wait_checks_come_before_the_unissued_check() {
            let first = new_device();
            let second = new_device();
            let src = buffer_with(&first, &ramp());
            let dst = buffer_with(&first, &[0xEE; LEN as usize]);
            let issued = submit_copy(&first, &src, &dst);
            assert_eq!(first.wait_blocking(issued, None), Ok(()));
            let unissued = SubmitToken::__backend_new(
                issued.generation,
                issued.sequence + 1,
                issued.__backend_device_id(),
            );
            for token in [issued, unissued] {
                assert_eq!(
                    second.wait_blocking(token, Some(Duration::ZERO)),
                    Err(ContractError::DeviceMismatch)
                );
            }
            inject(
                first.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown),
            )
            .expect("loss");
            let generation = first.generation();
            for timeout in [None, Some(Duration::ZERO)] {
                assert_eq!(
                    first.wait_blocking(unissued, timeout),
                    Err(ContractError::DeviceLost { generation })
                );
            }
        }
    }

    /// `allocate` の上限の device の要る試験（TASK-315 の 1/3）。上限を 1 バイト超える確保が Metal の確保 API を
    /// 呼ぶ前に `InvalidArgument` で拒まれ、上限ちょうどの確保が確保 API を 1 回呼んで通ることを、
    /// 具体型の device の確保 API の呼び出しの回数で照らす。
    #[cfg(test)]
    mod allocate_limit_device_tests {
        use super::*;

        /// 上限の小さい device の上限。
        const SMALL_LIMIT: u64 = 1 << 20;

        fn rw() -> BufferUsage {
            BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        /// `max_buffer_bytes` を `limit` にした device。
        fn device_with_limit(limit: u64) -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: limit,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        /// `max_buffer_bytes` を Metal の `maxBufferLength` にした device（`request` と同じ値）。
        fn device_with_the_native_limit() -> MetalDevice {
            let native = MTLCreateSystemDefaultDevice().expect("default device");
            let limit = u64::try_from(native.maxBufferLength()).expect("fits in u64");
            device_with_limit(limit)
        }

        /// 上限を超える確保の拒否の値（共通の `validate_allocation_size` の文言）。
        fn over_the_limit(byte_len: u64, limit: u64) -> Option<ContractError> {
            Some(ContractError::InvalidArgument(format!(
                "allocation size ({byte_len}) exceeds max_buffer_bytes ({limit})"
            )))
        }

        /// 上限を 1 バイト超える確保は `InvalidArgument` で、確保 API を呼ばない。表と 2 つの一覧は 0 件のまま。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn one_byte_over_the_limit_is_rejected_before_the_native_call() {
            let device = device_with_limit(SMALL_LIMIT);
            let over = SMALL_LIMIT + 1;
            assert_eq!(
                device.allocate(over, rw()).err(),
                over_the_limit(over, SMALL_LIMIT)
            );
            assert_eq!(device.test_native_allocation_calls(), 0);
            assert_eq!(device.lock_buffers().map.len(), 0);
            assert_eq!(device.test_pool_len(), 0);
            assert_eq!(device.test_pending_release_count(), 0);
        }

        /// 上限ちょうどの確保は通り、確保 API を 1 回呼ぶ。ハンドルの大きさは上限と同じ。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn an_allocation_at_the_limit_succeeds_with_one_native_call() {
            let device = device_with_limit(SMALL_LIMIT);
            let handle = device.allocate(SMALL_LIMIT, rw()).expect("allocate");
            assert_eq!(handle.size(), SMALL_LIMIT);
            assert_eq!(device.test_native_allocation_calls(), 1);
            device.free(handle);
        }

        /// 上限を 1 バイト超えて拒んだ後も、同じ device の上限ちょうどの確保は通り、確保 API の回数は 1 だけ増える。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_rejected_allocation_leaves_the_next_one_at_the_limit_working() {
            let device = device_with_limit(SMALL_LIMIT);
            let over = SMALL_LIMIT + 1;
            assert_eq!(
                device.allocate(over, rw()).err(),
                over_the_limit(over, SMALL_LIMIT)
            );
            assert_eq!(
                device.allocate(over, rw()).err(),
                over_the_limit(over, SMALL_LIMIT)
            );
            assert_eq!(device.test_native_allocation_calls(), 0);
            let handle = device.allocate(SMALL_LIMIT, rw()).expect("allocate");
            assert_eq!(handle.size(), SMALL_LIMIT);
            assert_eq!(device.test_native_allocation_calls(), 1);
            device.free(handle);
        }

        /// `maxBufferLength` を上限にした device でも、1 バイト超える確保は確保 API を呼ばずに `InvalidArgument`。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn one_byte_over_the_native_limit_is_rejected_before_the_native_call() {
            let device = device_with_the_native_limit();
            let limit = device.limits().max_buffer_bytes;
            let over = limit.checked_add(1).expect("limit plus one");
            assert_eq!(
                device.allocate(over, rw()).err(),
                over_the_limit(over, limit)
            );
            assert_eq!(device.test_native_allocation_calls(), 0);
            assert_eq!(device.lock_buffers().map.len(), 0);
        }
    }

    /// 模擬の OOM の後の継続の device の要る試験（TASK-315 の 2/3）。故障の差し込みのデコレータを具体型の device に
    /// かぶせて 3 回目の `allocate` を失敗させ、失敗の前後の遅延解放の件数・再利用の件数・確保 API の呼び出しの回数と、
    /// その後の `allocate`・`submit` を照らす。`wait_blocking` は 5 秒の上限つきで呼ぶ。
    #[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
    mod oom_device_tests {
        use super::*;
        use fandhe_silicon_core::fault::decorator::{FaultInjecting, FaultScript};
        use std::time::Duration;

        const LEN: u64 = 16;
        const WAIT_LIMIT: Duration = Duration::from_secs(5);

        fn new_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn rw() -> BufferUsage {
            BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        fn ramp() -> Vec<u8> {
            (0..LEN as u8).collect()
        }

        /// デコレータ越しに `LEN` バイトを確保する。
        fn allocate_through(
            decorator: &FaultInjecting<&MetalDevice>,
        ) -> Result<BufferHandle, ContractError> {
            decorator.allocate_with(LEN, |device, byte_len| device.allocate(byte_len, rw()))
        }

        /// デコレータ越しに、`record` で記録を積んだ記録先 1 つの投入を流す。
        fn submit_through(
            decorator: &FaultInjecting<&MetalDevice>,
            record: impl FnOnce(&MetalDevice, &mut CommandEncoder) -> Result<(), ContractError>,
        ) -> SubmitToken {
            decorator
                .submit_with(|device| {
                    let mut enc = device.create_encoder();
                    record(device, &mut enc)?;
                    device.submit(enc, &[])
                })
                .expect("submit")
        }

        /// (遅延解放の件数, 再利用の一覧から取り出した回数, 再利用の一覧の件数, 確保 API の呼び出しの回数)。
        fn counts(device: &MetalDevice) -> (usize, u64, usize, u64) {
            (
                device.test_pending_release_count(),
                device.test_pool_reuse_count(),
                device.test_pool_len(),
                device.test_native_allocation_calls(),
            )
        }

        /// 3 回目の `allocate` を差し込みで失敗させると `AllocationFailed { requested_bytes: 16 }` で、前後で
        /// 遅延解放の件数・再利用の件数・確保 API の回数は変わらない。その後の `allocate`・`submit` は通り、
        /// 写した先が元の並びと一致する。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn the_third_allocation_fails_and_the_device_keeps_working() {
            let device = new_device();
            let pass = FaultInjecting::new(&device, FaultScript::PassThrough);
            let oom = FaultInjecting::new(&device, FaultScript::AllocationFails);
            let first = allocate_through(&pass).expect("first allocate");
            device.free(first);
            assert_eq!(counts(&device), (0, 0, 1, 1));
            let second = allocate_through(&pass).expect("second allocate");
            assert_eq!(counts(&device), (0, 1, 0, 1));
            device.hold_commits();
            let held = submit_through(&pass, |device, enc| {
                device.clear_buffer(enc, &second, 0, LEN)
            });
            assert_eq!(device.poll(held), CompletionState::Pending);
            device.free(second);
            let before = counts(&device);
            assert_eq!(before, (1, 1, 0, 1));
            assert_eq!(
                allocate_through(&oom).err(),
                Some(ContractError::AllocationFailed {
                    requested_bytes: LEN
                })
            );
            assert_eq!(counts(&device), before);
            let src = allocate_through(&pass).expect("allocate after the failure");
            assert_eq!(src.size(), LEN);
            assert_eq!(counts(&device), (1, 1, 0, 2));
            device.release_held_commits();
            assert_eq!(device.wait_blocking(held, Some(WAIT_LIMIT)), Ok(()));
            assert_eq!(device.poll(held), CompletionState::Complete);
            assert_eq!(counts(&device), (0, 1, 1, 2));
            device.upload(&src, 0, &ramp()).expect("upload");
            let dst = allocate_through(&pass).expect("allocate from the pool");
            assert_eq!(counts(&device), (0, 2, 0, 2));
            let token = submit_through(&pass, |device, enc| {
                device.copy_buffer_to_buffer(enc, &src, 0, &dst, 0, LEN)
            });
            assert_eq!(device.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));
            assert_eq!(device.poll(token), CompletionState::Complete);
            assert_eq!(
                device.download_blocking(&dst, 0, LEN).expect("download"),
                ramp()
            );
            assert_eq!(pass.submit_call_count(), 2);
            assert_eq!(oom.submit_call_count(), 0);
            device.free(src);
            device.free(dst);
        }
    }

    /// 実際のロストとして扱う値の表が Metal の定数と同じ値であることの固定（TASK-192。device に触らない）。
    #[cfg(test)]
    mod loss_code_constant_tests {
        use super::super::{DEVICE_LOSS_CODES, is_device_loss_code};
        use objc2_metal::MTLCommandBufferError;

        fn code(error: MTLCommandBufferError) -> isize {
            isize::try_from(error.0).expect("fits isize")
        }

        #[test]
        fn the_loss_codes_are_the_metal_constants() {
            assert_eq!(
                DEVICE_LOSS_CODES,
                [
                    code(MTLCommandBufferError::Timeout),
                    code(MTLCommandBufferError::AccessRevoked),
                    code(MTLCommandBufferError::NotPermitted),
                    code(MTLCommandBufferError::DeviceRemoved),
                ]
            );
        }

        #[test]
        fn the_other_metal_constants_are_not_loss_codes() {
            for error in [
                MTLCommandBufferError::None,
                MTLCommandBufferError::Internal,
                MTLCommandBufferError::PageFault,
                MTLCommandBufferError::OutOfMemory,
                MTLCommandBufferError::InvalidResource,
                MTLCommandBufferError::Memoryless,
                MTLCommandBufferError::StackOverflow,
            ] {
                assert!(!is_device_loss_code(code(error)), "{}", error.0);
            }
        }
    }

    /// ロストの後の操作の拒否と、作り直した device の動きの device の要る試験（TASK-186 の 2/3）。
    /// ロストの通知・世代の進み方・13 の操作の拒否・自動で作り直さないこと・新しい `request` の device での
    /// 確保から読み戻しまでを、具体型の device と公開の `request` の戻りで照らす。
    #[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
    mod lost_invalidation_device_tests {
        use super::*;
        use fandhe_silicon_core::execution::{Binding, DType};
        use fandhe_silicon_core::fault::{HookFault, inject};
        use std::time::{Duration, Instant};

        /// `download_async` の callback が受けた結果を溜める入れ物。
        type Received = Arc<Mutex<Vec<Result<Vec<u8>, ContractError>>>>;

        const SCALE_KERNEL: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            kernel void scale(device const uint* src [[buffer(0)]],\n\
                device uint* dst [[buffer(1)]],\n\
                uint gid [[thread_position_in_grid]]) {\n\
                dst[gid] = src[gid] * 3 + 5;\n\
            }\n";

        const LEN: u64 = 64;

        fn new_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn rw() -> BufferUsage {
            BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        fn seen_by(device: &MetalDevice) -> Arc<Mutex<Vec<DeviceLostReason>>> {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&seen);
            DeviceLostNotify::set_lost_callback(
                device,
                Box::new(move |reason| sink.lock().unwrap().push(reason)),
            );
            seen
        }

        fn lose(device: &dyn Device) {
            inject(
                device.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown),
            )
            .expect("loss");
        }

        fn scale_pipeline(compute: &dyn ComputeOps) -> PipelineHandle {
            compute
                .create_pipeline(
                    PipelineInput::Msl {
                        source: SCALE_KERNEL,
                        entry_point: "scale",
                    },
                    &BindingLayout::new(vec![0, 1]),
                )
                .expect("create_pipeline")
        }

        fn input_bytes() -> Vec<u8> {
            (0..LEN as u32 / 4).flat_map(|i| i.to_le_bytes()).collect()
        }

        fn expected_bytes() -> Vec<u8> {
            (0..LEN as u32 / 4)
                .flat_map(|i| (i * 3 + 5).to_le_bytes())
                .collect()
        }

        /// DEV-137・DEV-140 のポインタ。2 回のロストでも通知は 1 回で、世代は 1 回だけ進む。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn two_losses_call_the_callback_once_and_move_the_generation_once() {
            let device = new_device();
            let seen = seen_by(&device);
            let before = device.generation();
            lose(&device);
            let after = device.generation();
            lose(&device);
            assert_eq!(*seen.lock().unwrap(), [DeviceLostReason::Unknown]);
            assert!(after > before);
            assert_eq!(device.generation(), after);
        }

        /// DEV-141 のポインタ。ロストの後は、一覧の操作が何も起こさずに `DeviceLost` を返し、2 回繰り返しても同じ。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn the_listed_operations_issue_nothing_after_the_loss() {
            let device = new_device();
            let a = device.allocate(LEN, rw()).expect("allocate a");
            let b = device.allocate(LEN, rw()).expect("allocate b");
            device.upload(&a, 0, &input_bytes()).expect("upload");
            let issued = device.submit(device.create_encoder(), &[]).expect("submit");
            device.wait_blocking(issued, None).expect("wait_blocking");
            let pipeline = scale_pipeline(&device);
            let recorded = |count: usize| -> Vec<CommandEncoder> {
                (0..count)
                    .map(|_| {
                        let mut enc = device.create_encoder();
                        device
                            .dispatch(
                                &mut enc,
                                &pipeline,
                                &[Binding::new(0, &a, 0), Binding::new(1, &b, 0)],
                                [4, 1, 1],
                            )
                            .expect("dispatch");
                        enc
                    })
                    .collect()
            };
            let mut recorded_for_submit = recorded(2);
            let mut recorded_for_many = recorded(2);
            let mut empties = [device.create_encoder(), device.create_encoder()];

            let buffers_before = {
                let guard = device.lock_buffers();
                (guard.map.len(), guard.next_id)
            };
            let sequence_before = device.lock_submissions().next_sequence;
            lose(&device);
            let generation = device.generation();
            let lost = || Err(ContractError::DeviceLost { generation });

            for empty in &mut empties {
                assert_eq!(device.allocate(LEN, rw()).map(|_| ()), lost());
                assert_eq!(device.upload(&a, 0, &input_bytes()), lost());
                assert_eq!(device.download_blocking(&a, 0, LEN).map(|_| ()), lost());
                let started = Instant::now();
                assert_eq!(
                    device.wait_blocking(issued, Some(Duration::from_secs(5))),
                    lost()
                );
                assert!(started.elapsed() < Duration::from_secs(5));
                assert_eq!(
                    device.dispatch(
                        empty,
                        &pipeline,
                        &[Binding::new(0, &a, 0), Binding::new(1, &b, 0)],
                        [4, 1, 1],
                    ),
                    lost()
                );
                assert_eq!(
                    device
                        .submit(recorded_for_submit.remove(0), &[])
                        .map(|_| ()),
                    lost()
                );

                let got: Received = Arc::new(Mutex::new(Vec::new()));
                let sink = Arc::clone(&got);
                device.download_async(&a, 0, LEN, Box::new(move |r| sink.lock().unwrap().push(r)));
                assert_eq!(
                    *got.lock().unwrap(),
                    [Err(ContractError::DeviceLost { generation })]
                );
                assert_eq!(
                    device
                        .submit_many(vec![recorded_for_many.remove(0)], &[], &[])
                        .map(|_| ()),
                    lost()
                );
                let shape = [16_u64];
                let stride = [1_i64];
                let declared = [
                    OperandSpec {
                        slot: 0,
                        dtype: DType::U32,
                        shape: &shape,
                        stride: &stride,
                        alignment: 4,
                    },
                    OperandSpec {
                        slot: 1,
                        dtype: DType::U32,
                        shape: &shape,
                        stride: &stride,
                        alignment: 4,
                    },
                ];
                assert_eq!(
                    device.dispatch_checked(
                        empty,
                        &pipeline,
                        &[Binding::new(0, &a, 0), Binding::new(1, &b, 0)],
                        &[],
                        &declared,
                        [4, 1, 1],
                        [1, 1, 1],
                        &[],
                    ),
                    lost()
                );
                assert_eq!(
                    device.copy_buffer_to_buffer(empty, &a, 0, &b, 0, LEN),
                    lost()
                );
                assert_eq!(device.clear_buffer(empty, &a, 0, LEN), lost());
                assert_eq!(device.poll(issued), CompletionState::Lost);
                assert_eq!(device.poll_ex(issued), CompletionStateEx::Lost);
                assert_eq!(device.generation(), generation);
            }

            {
                let guard = device.lock_buffers();
                assert_eq!((guard.map.len(), guard.next_id), buffers_before);
            }
            assert_eq!(device.lock_submissions().next_sequence, sequence_before);
            device.free(a);
            assert_eq!(device.lock_buffers().map.len(), buffers_before.0 - 1);
        }

        /// DEV-147 のポインタ。ロストの後に `request` で得た新しい device は、確保・upload・投入・読み戻しが通る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_new_request_after_the_loss_runs_a_dispatch_and_reads_back() {
            let lost_device = new_device();
            let before = lost_device.generation();
            lose(&lost_device);
            let after = lost_device.generation();

            let fresh = MetalDeviceProvider::request(DeviceRequest {
                backend: BackendKind::Metal,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            })
            .expect("request");
            assert!(fresh.generation() > before);
            assert!(fresh.generation() > after);

            let memory = fresh.memory();
            let src = memory.allocate(LEN, rw()).expect("allocate src");
            let dst = memory.allocate(LEN, rw()).expect("allocate dst");
            memory.upload(&src, 0, &input_bytes()).expect("upload");
            let pipeline = scale_pipeline(fresh.compute().expect("compute"));
            let queue = fresh.queue();
            let mut enc = queue.create_encoder();
            queue
                .dispatch(
                    &mut enc,
                    &pipeline,
                    &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                    [16, 1, 1],
                )
                .expect("dispatch");
            let token = queue.submit(enc, &[]).expect("submit");
            queue
                .wait_blocking(token, Some(Duration::from_secs(10)))
                .expect("wait_blocking");
            assert_eq!(
                memory.download_blocking(&dst, 0, LEN).expect("download"),
                expected_bytes()
            );
            assert_eq!(
                lost_device.allocate(LEN, rw()).map(|_| ()),
                Err(ContractError::DeviceLost {
                    generation: lost_device.generation()
                })
            );
        }
    }
    /// 実際のロストの検出の差し込みの device の要る試験（TASK-192 の 2/3）。
    /// 投入のコマンドバッファに試験のビルドだけの差し込みでエラーの値を持たせ、検出の経路が値を受けたときの通知の回数・
    /// 世代・その後の操作の値・通知と完了の callback の順・ロストでない値の扱いを、具体型の device で照らす。
    #[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
    mod loss_detection_device_tests {
        use super::super::DEVICE_LOSS_CODES;
        use super::*;
        use fandhe_silicon_core::fault::{HookFault, inject};
        use objc2_metal::MTLCommandBufferError;
        use std::time::Duration;

        const LEN: u64 = 64;

        type Log = Arc<Mutex<Vec<String>>>;

        fn new_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn rw() -> BufferUsage {
            BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        /// ロストの通知と完了の callback が受けた値を、呼ばれた順に 1 つの列へ溜める。
        fn log_losses(device: &MetalDevice) -> Log {
            let log: Log = Arc::default();
            let sink = Arc::clone(&log);
            DeviceLostNotify::set_lost_callback(
                device,
                Box::new(move |reason| sink.lock().unwrap().push(format!("lost {reason:?}"))),
            );
            log
        }

        fn entries(log: &Log) -> Vec<String> {
            log.lock().unwrap().clone()
        }

        /// 記録の無い投入を 1 つ流す。
        fn submit_empty(device: &MetalDevice) -> SubmitToken {
            device.submit(device.create_encoder(), &[]).expect("submit")
        }

        /// `token` の投入の未回収の列の全部のコマンドバッファに、エラーの値 `code` を持たせる。
        fn inject_code(device: &MetalDevice, token: SubmitToken, code: isize) {
            let subs = device.lock_submissions();
            let group = subs
                .pending
                .get(&token.sequence)
                .expect("the submission is still in the table");
            let mut injected = device.injected_errors.lock().unwrap();
            for buffer in group {
                injected.push((buffer.clone(), code));
            }
        }

        /// 新しい device に、通知の列・確保したバッファ・差し込んだ投入の印・差し込む前の世代を用意する。
        fn prepared(code: isize) -> (MetalDevice, Log, BufferHandle, SubmitToken, u64) {
            let device = new_device();
            let log = log_losses(&device);
            let buffer = device.allocate(LEN, rw()).expect("allocate");
            let token = submit_empty(&device);
            inject_code(&device, token, code);
            let before = device.generation();
            (device, log, buffer, token, before)
        }

        fn lost_at(generation: u64) -> Option<ContractError> {
            Some(ContractError::DeviceLost { generation })
        }

        // DEV-144
        /// ロストの 4 つの値のどれでも、`poll_ex` が `Lost` を返し、通知が `Unknown` で 1 回呼ばれ、世代が 1 回進む。
        /// その後の操作は進んだ世代の `DeviceLost`（`poll`・`poll_ex` は `Lost`）で、繰り返しても通知と世代は変わらない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn each_loss_code_notifies_once_and_later_operations_are_lost() {
            for code in DEVICE_LOSS_CODES {
                let (device, log, buffer, token, before) = prepared(code);
                assert_eq!(device.poll_ex(token), CompletionStateEx::Lost, "{code}");
                let after = device.generation();
                assert!(after > before, "{code}");
                for _ in 0..2 {
                    assert_eq!(device.allocate(LEN, rw()).err(), lost_at(after), "{code}");
                    assert_eq!(device.upload(&buffer, 0, &[1; 4]).err(), lost_at(after));
                    assert_eq!(
                        device.download_blocking(&buffer, 0, 4).err(),
                        lost_at(after)
                    );
                    assert_eq!(
                        device.submit(device.create_encoder(), &[]).err(),
                        lost_at(after)
                    );
                    assert_eq!(device.wait_blocking(token, None).err(), lost_at(after));
                    assert_eq!(device.poll(token), CompletionState::Lost);
                    assert_eq!(device.poll_ex(token), CompletionStateEx::Lost);
                }
                assert_eq!(device.generation(), after, "{code}");
                assert_eq!(entries(&log), vec!["lost Unknown".to_string()], "{code}");
                device.free(buffer);
            }
        }

        /// 検出する入口ごとに、その呼び出し自身がロストへ移し、進んだ世代の値（`poll`・`poll_ex` は `Lost`、
        /// ほかは `DeviceLost`）を返し、通知が 1 回呼ばれる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn each_entry_point_that_observes_the_loss_moves_the_device() {
            let entry_points = [
                "poll",
                "poll_ex",
                "wait_blocking(None)",
                "wait_blocking(Some)",
                "allocate",
                "upload",
                "submit",
            ];
            for entry in entry_points {
                let (device, log, buffer, token, before) =
                    prepared(isize::try_from(MTLCommandBufferError::Timeout.0).unwrap());
                let returned_lost = match entry {
                    "poll" => device.poll(token) == CompletionState::Lost,
                    "poll_ex" => device.poll_ex(token) == CompletionStateEx::Lost,
                    "wait_blocking(None)" => {
                        device.wait_blocking(token, None).err() == lost_at(device.generation())
                    }
                    "wait_blocking(Some)" => {
                        device
                            .wait_blocking(token, Some(Duration::from_secs(5)))
                            .err()
                            == lost_at(device.generation())
                    }
                    "allocate" => device.allocate(LEN, rw()).err() == lost_at(device.generation()),
                    "upload" => {
                        device.upload(&buffer, 0, &[1; 4]).err() == lost_at(device.generation())
                    }
                    _ => {
                        device.submit(device.create_encoder(), &[]).err()
                            == lost_at(device.generation())
                    }
                };
                assert!(returned_lost, "{entry}");
                assert!(device.generation() > before, "{entry}");
                assert_eq!(entries(&log), vec!["lost Unknown".to_string()], "{entry}");
            }
        }

        /// ロストでない値と値の無い失敗は、ロストへ移さない。`poll_ex` は `RuntimeError`、`poll` は `Lost`、
        /// `wait_blocking` は `BackendFailure` で、世代は変わらず通知は呼ばれず、その後の確保と投入の待ちは通る。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_code_that_is_not_a_loss_keeps_the_device_usable() {
            for code in [0, 1, 3, 8, 9, 10, 12, 99] {
                let (device, log, buffer, token, before) = prepared(code);
                assert_eq!(
                    device.poll_ex(token),
                    CompletionStateEx::RuntimeError,
                    "{code}"
                );
                assert_eq!(device.poll(token), CompletionState::Lost, "{code}");
                assert!(
                    matches!(
                        device.wait_blocking(token, None),
                        Err(ContractError::BackendFailure { .. })
                    ),
                    "{code}"
                );
                assert_eq!(device.generation(), before, "{code}");
                assert!(entries(&log).is_empty(), "{code}");
                let other = device.allocate(LEN, rw()).expect("allocate");
                let next = submit_empty(&device);
                assert_eq!(device.wait_blocking(next, None), Ok(()), "{code}");
                device.free(other);
                device.free(buffer);
            }
        }

        /// 検出でロストへ移すと、ロストの通知が先に呼ばれ、その後に、呼ばれていない完了の callback が `Lost` で
        /// 1 回呼ばれる。門を開けて完了させても、callback は重ねて呼ばれない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn the_notice_comes_before_the_pending_completion_callback() {
            let device = new_device();
            let log = log_losses(&device);
            let src = device.allocate(LEN, rw()).expect("allocate");
            let dst = device.allocate(LEN, rw()).expect("allocate");
            assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
            let mut enc = device.create_encoder();
            device
                .copy_buffer_to_buffer(&mut enc, &src, 0, &dst, 0, LEN)
                .expect("copy");
            let gated = device.submit(enc, &[]).expect("submit");
            let sink = Arc::clone(&log);
            device.on_complete(
                gated,
                Box::new(move |state| sink.lock().unwrap().push(format!("complete {state:?}"))),
            );
            let failing = submit_empty(&device);
            inject_code(
                &device,
                failing,
                isize::try_from(MTLCommandBufferError::AccessRevoked.0).unwrap(),
            );
            assert_eq!(device.poll(failing), CompletionState::Lost);
            assert_eq!(
                entries(&log),
                vec!["lost Unknown".to_string(), "complete Lost".to_string()]
            );
            assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
            assert_eq!(device.poll(gated), CompletionState::Lost);
            assert_eq!(entries(&log).len(), 2);
        }

        /// 検出でロストへ移した device を `Device::destroy` で壊しても、`Drop` で落としても、通知は重ねて呼ばれない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn destroying_or_dropping_after_a_detected_loss_does_not_notify_again() {
            let code = isize::try_from(MTLCommandBufferError::DeviceRemoved.0).unwrap();
            let (device, log, buffer, token, _) = prepared(code);
            assert_eq!(device.poll(token), CompletionState::Lost);
            device.free(buffer);
            Device::destroy(Box::new(device));
            assert_eq!(entries(&log), vec!["lost Unknown".to_string()]);

            let (device, log, buffer, token, _) = prepared(code);
            assert_eq!(device.poll(token), CompletionState::Lost);
            device.free(buffer);
            drop(device);
            assert_eq!(entries(&log), vec!["lost Unknown".to_string()]);
        }
    }

    /// dispatch の記録の時点の拒否の、Metal の device に触る試験（TASK-776 の 2/3）。拒んだ呼び出しが記録先の記録を
    /// 変えないことを照らし、通った記録は投入して数え先の値を読む。`dispatch`・`dispatch_ex`・`dispatch_checked` の
    /// 3 つの口に同じ入力を渡す。
    #[cfg(test)]
    mod dispatch_check_device_tests {
        use super::*;
        use fandhe_silicon_core::execution::{Binding, DType};

        /// 各スレッドが `out[0]` に 1 を足す。`out` の先頭の 1 語だけを使う。
        const COUNT: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            kernel void count(device atomic_uint* out [[buffer(0)]]) {\n\
                atomic_fetch_add_explicit(out, 1u, memory_order_relaxed);\n\
            }\n";

        /// 偽造したパイプラインの内部 id。
        const FORGED_ID: u64 = 999_999;

        /// dispatch の次元の上限を引数の値にした device。ほかの上限は `device_tests` の device と同じ。
        fn device_with_dims(max_dispatch_dims: [u32; 3]) -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims,
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn device() -> MetalDevice {
            device_with_dims([u32::MAX; 3])
        }

        fn usage() -> BufferUsage {
            BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        /// `COUNT` のパイプライン。配置は slot 0 だけ。
        fn count_pipeline(d: &MetalDevice) -> PipelineHandle {
            d.create_pipeline(
                PipelineInput::Msl {
                    source: COUNT,
                    entry_point: "count",
                },
                &BindingLayout::new(vec![0]),
            )
            .expect("create_pipeline")
        }

        /// 0 で始まる 4 バイトの数え先。
        fn counter(d: &MetalDevice) -> BufferHandle {
            let h = d.allocate(4, usage()).expect("allocate");
            d.upload(&h, 0, &[0; 4]).expect("upload");
            h
        }

        fn read_count(d: &MetalDevice, h: &BufferHandle) -> u32 {
            let bytes = d
                .read_range("download_blocking", h, 0, 4)
                .expect("read_range");
            let (words, rest) = bytes.as_chunks::<4>();
            assert!(rest.is_empty());
            assert_eq!(words.len(), 1);
            u32::from_le_bytes(words[0])
        }

        fn records_of(d: &MetalDevice, encoder: &CommandEncoder) -> usize {
            d.open
                .lock()
                .get(&encoder.__backend_id())
                .map_or(0, Vec::len)
        }

        /// 投入して、10 秒まで `poll` を繰り返し、`Complete` になることを確かめる。
        fn submit_and_wait(d: &MetalDevice, encoder: CommandEncoder) {
            let token = d.submit(encoder, &[]).expect("submit");
            let started = std::time::Instant::now();
            loop {
                match d.poll(token) {
                    CompletionState::Pending => {}
                    state => {
                        assert_eq!(state, CompletionState::Complete);
                        return;
                    }
                }
                assert!(
                    started.elapsed() < std::time::Duration::from_secs(10),
                    "submission did not complete"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }

        /// `dispatch_checked` に数え先 1 語の宣言を渡して呼ぶ。`threads_per_threadgroup` は `[1, 1, 1]`。
        fn checked(
            d: &MetalDevice,
            e: &mut CommandEncoder,
            p: &PipelineHandle,
            out: &BufferHandle,
            dims: [u32; 3],
        ) -> Result<(), ContractError> {
            let shape = [1_u64];
            let declared = [OperandSpec {
                slot: 0,
                dtype: DType::U32,
                shape: &shape,
                stride: &[],
                alignment: 0,
            }];
            d.dispatch_checked(
                e,
                p,
                &[Binding::new(0, out, 0)],
                &[],
                &declared,
                dims,
                [1, 1, 1],
                &[],
            )
        }

        /// `dispatch_ex` に数え先の束縛を渡して呼ぶ。`threads_per_threadgroup` は `[1, 1, 1]`。
        fn ex(
            d: &MetalDevice,
            e: &mut CommandEncoder,
            p: &PipelineHandle,
            out: &BufferHandle,
            dims: [u32; 3],
        ) -> Result<(), ContractError> {
            d.dispatch_ex(e, p, &[Binding::new(0, out, 0)], &[], dims, [1, 1, 1], &[])
        }

        /// `InvalidArgument` で、理由の文が `expected` と全文で同じことを照らす。
        fn assert_invalid(result: Result<(), ContractError>, expected: &str) {
            match result {
                Err(ContractError::InvalidArgument(msg)) => assert_eq!(msg, expected),
                other => panic!("expected InvalidArgument {expected:?}, got {other:?}"),
            }
        }

        // COMP-77
        /// 内部 id 999,999 の偽造したパイプラインを渡す 3 つの口は `pipeline handle is not in this device's table` で、
        /// 記録先の前の記録を変えない。偽造したパイプラインは、0 を含む `dispatch_dims` より先に当たる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dispatch_entries_reject_a_forged_pipeline_before_recording() {
            let d = device();
            let p = count_pipeline(&d);
            assert_ne!(p.__backend_id(), FORGED_ID);
            let forged = PipelineHandle::__backend_new(FORGED_ID, d.id);
            let out = counter(&d);
            let mut e = d.create_encoder();
            d.dispatch(&mut e, &p, &[Binding::new(0, &out, 0)], [4, 1, 1])
                .expect("dispatch");
            let unknown = "pipeline handle is not in this device's table";
            assert_invalid(
                d.dispatch(&mut e, &forged, &[Binding::new(0, &out, 0)], [4, 1, 1]),
                unknown,
            );
            assert_invalid(ex(&d, &mut e, &forged, &out, [0, 1, 1]), unknown);
            assert_invalid(checked(&d, &mut e, &forged, &out, [4, 1, 1]), unknown);
            assert_eq!(records_of(&d, &e), 1);
            submit_and_wait(&d, e);
            assert_eq!(read_count(&d, &out), 4);
        }

        // COMP-78
        /// 別の device で作った、自 device のパイプラインと同じ内部 id のパイプラインを渡す 3 つの口は
        /// `DeviceMismatch` で、記録先の前の記録を変えない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dispatch_entries_reject_a_pipeline_of_another_device_with_the_same_id() {
            let d = device();
            let other = device();
            let p = count_pipeline(&d);
            let q = count_pipeline(&other);
            assert_eq!(q.__backend_id(), p.__backend_id());
            assert_ne!(q.__backend_device_id(), p.__backend_device_id());
            let out = counter(&d);
            let mut e = d.create_encoder();
            d.dispatch(&mut e, &p, &[Binding::new(0, &out, 0)], [4, 1, 1])
                .expect("dispatch");
            assert_eq!(
                d.dispatch(&mut e, &q, &[Binding::new(0, &out, 0)], [4, 1, 1]),
                Err(ContractError::DeviceMismatch)
            );
            assert_eq!(
                ex(&d, &mut e, &q, &out, [4, 1, 1]),
                Err(ContractError::DeviceMismatch)
            );
            assert_eq!(
                checked(&d, &mut e, &q, &out, [4, 1, 1]),
                Err(ContractError::DeviceMismatch)
            );
            assert_eq!(records_of(&d, &e), 1);
            submit_and_wait(&d, e);
            assert_eq!(read_count(&d, &out), 4);
        }

        // COMP-89
        /// 作っていない id の記録先・投入した記録先と同じ id の値・別の device の記録先を渡す 3 つの口は
        /// `encoder is not open on this device` を返し、別の device の記録先の記録は 0 件のまま。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dispatch_entries_reject_an_encoder_that_is_not_open() {
            let d = device();
            let other = device();
            let p = count_pipeline(&d);
            let out = counter(&d);
            let mut done = d.create_encoder();
            let done_id = done.__backend_id();
            d.dispatch(&mut done, &p, &[Binding::new(0, &out, 0)], [4, 1, 1])
                .expect("dispatch");
            submit_and_wait(&d, done);
            let mut forged = CommandEncoder::__backend_new(u64::MAX, None);
            // closer が無いので、この値を破棄しても `Drop` は何もしない。
            let mut stale = CommandEncoder::__backend_new(done_id, None);
            let mut foreign = other.create_encoder();
            let not_open = "encoder is not open on this device";
            for e in [&mut forged, &mut stale, &mut foreign] {
                assert_invalid(
                    d.dispatch(e, &p, &[Binding::new(0, &out, 0)], [4, 1, 1]),
                    not_open,
                );
                assert_invalid(ex(&d, e, &p, &out, [4, 1, 1]), not_open);
                assert_invalid(checked(&d, e, &p, &out, [4, 1, 1]), not_open);
            }
            assert_eq!(records_of(&other, &foreign), 0);
            assert_eq!(read_count(&d, &out), 4);
        }

        // COMP-81
        /// どれかの軸が 0 の `dispatch_dims` を渡す 3 つの口は `dispatch_dims contains zero` で、記録先の前の記録を
        /// 変えない。表に無いバッファは 0 より先に、0 は配置にあって渡されない slot より先に当たる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dispatch_entries_reject_dispatch_dims_with_a_zero_before_recording() {
            let d = device();
            let p = count_pipeline(&d);
            let out = counter(&d);
            let unknown =
                BufferHandle::__backend_new(d.current_generation(), u64::MAX, d.id, 4, usage());
            let mut e = d.create_encoder();
            d.dispatch(&mut e, &p, &[Binding::new(0, &out, 0)], [4, 1, 1])
                .expect("dispatch");
            let zero = "dispatch_dims contains zero";
            for dims in [[0, 1, 1], [1, 0, 1], [1, 1, 0]] {
                assert_invalid(
                    d.dispatch(&mut e, &p, &[Binding::new(0, &out, 0)], dims),
                    zero,
                );
                assert_invalid(ex(&d, &mut e, &p, &out, dims), zero);
                assert_invalid(checked(&d, &mut e, &p, &out, dims), zero);
            }
            assert_invalid(
                ex(&d, &mut e, &p, &unknown, [0, 1, 1]),
                "buffer handle is not in this device's table",
            );
            assert_invalid(
                d.dispatch_ex(&mut e, &p, &[], &[], [0, 1, 1], [1, 1, 1], &[]),
                zero,
            );
            assert_eq!(records_of(&d, &e), 1);
            submit_and_wait(&d, e);
            assert_eq!(read_count(&d, &out), 4);
        }

        // COMP-84
        /// `max_dispatch_dims` を `[4, 4, 4]` にした device で、`[4, 4, 4]` を渡す 3 つの口は記録して投入した後の
        /// 数え先が 64 になり、どれかの軸が 5 の値は `dispatch_dims exceeds the limit` で記録しない。上限の超過は、
        /// 配置にあって渡されない slot より先に当たる。上限が `[u32::MAX; 3]` の device では、`u32` の値は上限を
        /// 超えられない（`dispatch_check_tests` が `[u32::MAX; 3]` の通りを照らす）。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dispatch_entries_record_the_limit_and_reject_one_more() {
            let d = device_with_dims([4, 4, 4]);
            assert_eq!(d.limits().max_dispatch_dims, [4, 4, 4]);
            let p = count_pipeline(&d);
            let a = counter(&d);
            let b = counter(&d);
            let c = counter(&d);
            let mut e = d.create_encoder();
            d.dispatch(&mut e, &p, &[Binding::new(0, &a, 0)], [4, 4, 4])
                .expect("dispatch");
            ex(&d, &mut e, &p, &b, [4, 4, 4]).expect("dispatch_ex");
            checked(&d, &mut e, &p, &c, [4, 4, 4]).expect("dispatch_checked");
            let over = "dispatch_dims exceeds the limit";
            for dims in [[5, 1, 1], [1, 5, 1], [1, 1, 5]] {
                assert_invalid(
                    d.dispatch(&mut e, &p, &[Binding::new(0, &a, 0)], dims),
                    over,
                );
                assert_invalid(ex(&d, &mut e, &p, &b, dims), over);
                assert_invalid(checked(&d, &mut e, &p, &c, dims), over);
            }
            assert_invalid(
                d.dispatch_ex(&mut e, &p, &[], &[], [5, 1, 1], [1, 1, 1], &[]),
                over,
            );
            assert_eq!(records_of(&d, &e), 3);
            submit_and_wait(&d, e);
            assert_eq!(read_count(&d, &a), 64);
            assert_eq!(read_count(&d, &b), 64);
            assert_eq!(read_count(&d, &c), 64);
        }
    }

    /// パイプラインの要求の当て直しの dispatch の記録の、Metal の device に触る試験（TASK-176 のポインタ）。
    /// 不足の拒否が記録先を変えないこと、3 つの口が同じ当て直しを通ること、引数の検査とロストが先に当たることを照らす。
    #[cfg(all(test, feature = "fault-injection"))]
    mod requirement_dispatch_device_tests {
        use super::*;
        use fandhe_silicon_core::execution::{Binding, DType};
        use fandhe_silicon_core::fault::{HookFault, inject};
        use fandhe_silicon_core::feature_key::FEATURE_VULKAN_EXTERNAL_MEMORY_FD;

        /// 各スレッドが `out[0]` に 1 を足す。`out` の先頭の 1 語だけを使う。
        const COUNT: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            kernel void count(device atomic_uint* out [[buffer(0)]]) {\n\
                atomic_fetch_add_explicit(out, 1u, memory_order_relaxed);\n\
            }\n";

        fn device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn counter(d: &MetalDevice) -> BufferHandle {
            d.allocate(
                4,
                BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            )
            .expect("allocate")
        }

        fn records_of(d: &MetalDevice, encoder: &CommandEncoder) -> usize {
            d.open
                .lock()
                .get(&encoder.__backend_id())
                .map_or(0, Vec::len)
        }

        fn fd_requirement() -> Requirement {
            Requirement {
                feature: FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
                required: CapabilityLevel::S1,
            }
        }

        /// `COUNT` のパイプライン。要求の列は引数のとおりに持たせる。
        fn requiring(d: &MetalDevice, requirements: Vec<Requirement>) -> PipelineHandle {
            let layout = BindingLayout::new(vec![0]);
            let function = d
                .compile_function(
                    &PipelineInput::Msl {
                        source: COUNT,
                        entry_point: "count",
                    },
                    &layout,
                )
                .expect("compile_function");
            let state = d
                .device
                .newComputePipelineStateWithFunction_error(&function)
                .expect("pipeline state");
            d.register_pipeline_requiring(state, &layout, requirements)
                .expect("register")
        }

        fn ex(
            d: &MetalDevice,
            e: &mut CommandEncoder,
            p: &PipelineHandle,
            out: &BufferHandle,
            dims: [u32; 3],
        ) -> Result<(), ContractError> {
            d.dispatch_ex(e, p, &[Binding::new(0, out, 0)], &[], dims, [1, 1, 1], &[])
        }

        fn checked(
            d: &MetalDevice,
            e: &mut CommandEncoder,
            p: &PipelineHandle,
            out: &BufferHandle,
            dims: [u32; 3],
        ) -> Result<(), ContractError> {
            let shape = [1_u64];
            let declared = [OperandSpec {
                slot: 0,
                dtype: DType::U32,
                shape: &shape,
                stride: &[],
                alignment: 0,
            }];
            d.dispatch_checked(
                e,
                p,
                &[Binding::new(0, out, 0)],
                &[],
                &declared,
                dims,
                [1, 1, 1],
                &[],
            )
        }

        fn assert_invalid(result: Result<(), ContractError>, expected: &str) {
            match result {
                Err(ContractError::InvalidArgument(msg)) => assert_eq!(msg, expected),
                other => panic!("expected InvalidArgument {expected:?}, got {other:?}"),
            }
        }

        fn shortage() -> Result<(), ContractError> {
            Err(ContractError::CapabilityInsufficient {
                feature: FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
                required: CapabilityLevel::S1,
                actual: CapabilityLevel::Unsupported,
            })
        }

        // DEV-215
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dispatch_ex_rechecks_the_pipeline_requirements_before_recording() {
            let d = device();
            assert_eq!(
                d.query(FEATURE_VULKAN_EXTERNAL_MEMORY_FD),
                CapabilityLevel::Unsupported
            );
            let short = requiring(&d, vec![fd_requirement()]);
            let plain = requiring(&d, vec![]);
            assert_eq!(
                short.__backend_requirements(),
                [fd_requirement()].as_slice()
            );
            assert!(plain.__backend_requirements().is_empty());
            let out = counter(&d);
            let mut e = d.create_encoder();
            assert_eq!(ex(&d, &mut e, &short, &out, [1, 1, 1]), shortage());
            assert_eq!(records_of(&d, &e), 0);
            ex(&d, &mut e, &plain, &out, [1, 1, 1]).expect("plain");
            assert_eq!(records_of(&d, &e), 1);
            assert_eq!(ex(&d, &mut e, &short, &out, [1, 1, 1]), shortage());
            assert_eq!(records_of(&d, &e), 1);
        }

        // DEV-215
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dispatch_and_dispatch_checked_reach_the_same_recheck() {
            let d = device();
            let short = requiring(&d, vec![fd_requirement()]);
            let plain = requiring(&d, vec![]);
            let out = counter(&d);
            let mut e = d.create_encoder();
            for round in 1..=2 {
                d.dispatch(&mut e, &plain, &[Binding::new(0, &out, 0)], [1, 1, 1])
                    .expect("dispatch");
                checked(&d, &mut e, &plain, &out, [1, 1, 1]).expect("dispatch_checked");
                assert_eq!(records_of(&d, &e), 2 * round);
                assert_eq!(
                    d.dispatch(&mut e, &short, &[Binding::new(0, &out, 0)], [1, 1, 1]),
                    shortage()
                );
                assert_eq!(checked(&d, &mut e, &short, &out, [1, 1, 1]), shortage());
                assert_eq!(records_of(&d, &e), 2 * round);
            }
        }

        // DEV-215
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn dispatch_checks_the_record_operands_before_the_pipeline_requirements() {
            let d = device();
            let short = requiring(&d, vec![fd_requirement()]);
            let plain = requiring(&d, vec![]);
            let out = counter(&d);
            let mut e = d.create_encoder();
            ex(&d, &mut e, &plain, &out, [1, 1, 1]).expect("plain");
            let mut forged = CommandEncoder::__backend_new(u64::MAX, None);
            let not_open = "encoder is not open on this device";
            assert_invalid(
                d.dispatch(&mut forged, &short, &[Binding::new(0, &out, 0)], [1, 1, 1]),
                not_open,
            );
            assert_invalid(ex(&d, &mut forged, &short, &out, [1, 1, 1]), not_open);
            assert_invalid(checked(&d, &mut forged, &short, &out, [1, 1, 1]), not_open);
            let zero = "dispatch_dims contains zero";
            assert_invalid(
                d.dispatch(&mut e, &short, &[Binding::new(0, &out, 0)], [0, 1, 1]),
                zero,
            );
            assert_invalid(ex(&d, &mut e, &short, &out, [0, 1, 1]), zero);
            assert_invalid(checked(&d, &mut e, &short, &out, [0, 1, 1]), zero);
            assert_invalid(
                d.dispatch_ex(
                    &mut e,
                    &short,
                    &[Binding::new(1, &out, 0)],
                    &[],
                    [1, 1, 1],
                    [1, 1, 1],
                    &[],
                ),
                "slot 1 is not in the binding layout",
            );
            let undeclared = d.dispatch_checked(
                &mut e,
                &short,
                &[Binding::new(0, &out, 0)],
                &[],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            );
            assert!(
                matches!(&undeclared, Err(ContractError::InvalidArgument(m)) if m.starts_with("C7:")),
                "{undeclared:?}"
            );
            assert_eq!(records_of(&d, &e), 1);

            inject(
                d.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown),
            )
            .expect("loss");
            let lost = Err(ContractError::DeviceLost {
                generation: d.current_generation(),
            });
            assert_eq!(
                d.dispatch(&mut e, &short, &[Binding::new(0, &out, 0)], [1, 1, 1]),
                lost
            );
            assert_eq!(ex(&d, &mut e, &short, &out, [1, 1, 1]), lost);
            assert_eq!(checked(&d, &mut e, &short, &out, [1, 1, 1]), lost);
            assert_eq!(ex(&d, &mut forged, &short, &out, [1, 1, 1]), lost);
            assert_eq!(ex(&d, &mut e, &short, &out, [0, 1, 1]), lost);
            assert_eq!(records_of(&d, &e), 1);
        }
    }

    /// 描画のパイプラインの生成で能力の要求を照らす、Metal の device に触る試験（TASK-176 のポインタ）。
    #[cfg(all(test, feature = "graphics", feature = "fault-injection"))]
    mod requirement_render_device_tests {
        use super::*;
        use crate::backend_metal::METAL_FEATURE_TABLE;
        use fandhe_silicon_core::capability_requirement::{merge_requirements, satisfies};
        use fandhe_silicon_core::fault::{HookFault, inject};
        use fandhe_silicon_core::feature_key::FEATURE_VULKAN_EXTERNAL_MEMORY_FD;

        const SHADERS: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            vertex float4 plain_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]],\n\
                constant float4& scale [[buffer(1)]]) {\n\
                return points[id] * scale;\n\
            }\n\
            fragment float4 flat_fragment() { return float4(1.0); }\n";

        fn new_graphics_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            let mut created = MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            );
            created.graphics_enabled = true;
            created
        }

        fn msl(entry_point: &str) -> PipelineInput<'_> {
            PipelineInput::Msl {
                source: SHADERS,
                entry_point,
            }
        }

        fn fd_requirement() -> Requirement {
            Requirement {
                feature: FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
                required: CapabilityLevel::S1,
            }
        }

        fn shortage() -> ContractError {
            ContractError::CapabilityInsufficient {
                feature: FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
                required: CapabilityLevel::S1,
                actual: CapabilityLevel::Unsupported,
            }
        }

        /// 描画の表の件数と、次に払い出す番号。
        fn tables(d: &MetalDevice) -> (usize, u64) {
            let pipelines = d.lock_pipelines();
            (
                pipelines.render.len(),
                pipelines.next_id.load(Ordering::SeqCst),
            )
        }

        /// 2 つの口を同じ入力で呼ぶ。深度つきの口の深度は `Depth32Float`。
        fn both(
            d: &MetalDevice,
            layout: &BindingLayout,
            requirements: &[Requirement],
        ) -> [Result<PipelineHandle, ContractError>; 2] {
            [
                d.create_render_pipeline_with_requirements(
                    msl("plain_vertex"),
                    msl("flat_fragment"),
                    layout,
                    requirements,
                ),
                d.create_render_pipeline_with_depth_and_requirements(
                    msl("plain_vertex"),
                    msl("flat_fragment"),
                    layout,
                    DepthFormat::Depth32Float,
                    requirements,
                ),
            ]
        }

        // DEV-215
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_render_pipeline_with_a_short_requirement_is_rejected() {
            let d = new_graphics_device();
            assert_eq!(
                d.query(FEATURE_VULKAN_EXTERNAL_MEMORY_FD),
                CapabilityLevel::Unsupported
            );
            let before = tables(&d);
            for result in both(&d, &BindingLayout::new(vec![0, 1]), &[fd_requirement()]) {
                assert_eq!(result.err(), Some(shortage()));
            }
            assert_eq!(tables(&d), before);
        }

        // DEV-215
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_render_pipeline_keeps_the_declared_requirements() {
            let d = new_graphics_device();
            let layout = BindingLayout::new(vec![0, 1]);
            for result in both(&d, &layout, &[]) {
                assert!(result.expect("empty").__backend_requirements().is_empty());
            }
            let feature = METAL_FEATURE_TABLE
                .iter()
                .map(|row| row.feature)
                .find(|f| satisfies(d.query(*f), CapabilityLevel::S1))
                .expect("a feature the device satisfies at S1");
            let requirement = Requirement {
                feature,
                required: CapabilityLevel::S1,
            };
            let declared = [requirement, requirement];
            let expected = merge_requirements(&[], &declared).expect("merge");
            let before = tables(&d).0;
            let [plain, depth] = both(&d, &layout, &declared);
            let (plain, depth) = (plain.expect("plain"), depth.expect("depth"));
            for handle in [&plain, &depth] {
                assert_eq!(handle.__backend_requirements(), expected.as_slice());
                assert_eq!(handle.__backend_device_id(), d.id);
            }
            assert_eq!(tables(&d).0, before + 2);
            let pipelines = d.lock_pipelines();
            assert_eq!(
                pipelines
                    .render
                    .get(&depth.__backend_id())
                    .expect("depth")
                    .depth_format,
                Some(DepthFormat::Depth32Float)
            );
            drop(pipelines);
            let old = d
                .create_render_pipeline(msl("plain_vertex"), msl("flat_fragment"), &layout)
                .expect("create_render_pipeline");
            assert!(old.__backend_requirements().is_empty());
        }

        // DEV-215
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn the_render_input_checks_come_before_the_capability_check() {
            let d = new_graphics_device();
            let duplicate = BindingLayout::new(vec![0, 0]);
            let before = tables(&d);
            for result in both(&d, &duplicate, &[fd_requirement()]) {
                assert_eq!(
                    result.err(),
                    Some(ContractError::InvalidArgument(
                        "duplicate slot in binding layout: 0".into()
                    ))
                );
            }
            let s0 = [Requirement {
                feature: FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
                required: CapabilityLevel::S0,
            }];
            let merge_error = merge_requirements(&[], &s0).err();
            assert!(merge_error.is_some());
            for result in both(&d, &duplicate, &s0) {
                assert_eq!(result.err(), merge_error);
            }
            assert_eq!(tables(&d), before);

            inject(
                d.fault_hooks(),
                HookFault::DeviceLost(DeviceLostReason::Unknown),
            )
            .expect("loss");
            let lost = Some(ContractError::DeviceLost {
                generation: d.current_generation(),
            });
            for result in both(&d, &duplicate, &[fd_requirement()]) {
                assert_eq!(result.err(), lost);
            }
            assert_eq!(tables(&d), before);
        }
    }

    /// 定数の渡し方と、束縛の offset の超過の拒否の、Metal の device に触る試験（TASK-431 のポインタ）。
    /// 定数が slot ごとに届くこと、空の定数・上限を超える offset が記録先の記録を変えずに拒まれることを照らす。
    /// 定数の長さの合計の検査そのものは device に触らない `constant_total_tests` が受ける。
    #[cfg(test)]
    mod constant_device_tests {
        use super::*;
        use fandhe_silicon_core::execution::{Binding, ConstantBinding, DType};

        /// 3 つの定数を slot 1・3・5 で受け、`out[0..3]` へ順に書く。
        const THREE: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            kernel void three(device uint* out [[buffer(0)]], constant uint& a [[buffer(1)]], \
            constant uint& b [[buffer(3)]], constant uint& c [[buffer(5)]]) {\n\
                out[0] = a;\n\
                out[1] = b;\n\
                out[2] = c;\n\
            }\n";

        fn device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn usage() -> BufferUsage {
            BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        fn three_pipeline(d: &MetalDevice) -> PipelineHandle {
            d.create_pipeline(
                PipelineInput::Msl {
                    source: THREE,
                    entry_point: "three",
                },
                &BindingLayout::new(vec![0, 1, 3, 5]),
            )
            .expect("create_pipeline")
        }

        /// 0 で埋めた `len` バイトの出力用バッファ。
        fn zeroed(d: &MetalDevice, len: u64) -> BufferHandle {
            let h = d.allocate(len, usage()).expect("allocate");
            let zeros = vec![0_u8; usize::try_from(len).expect("len")];
            d.upload(&h, 0, &zeros).expect("upload");
            h
        }

        fn read_words(d: &MetalDevice, h: &BufferHandle, count: usize) -> Vec<u32> {
            let bytes = d
                .read_range("download_blocking", h, 0, (count * 4) as u64)
                .expect("read_range");
            let (words, rest) = bytes.as_chunks::<4>();
            assert!(rest.is_empty());
            words.iter().map(|w| u32::from_le_bytes(*w)).collect()
        }

        fn records_of(d: &MetalDevice, encoder: &CommandEncoder) -> usize {
            d.open
                .lock()
                .get(&encoder.__backend_id())
                .map_or(0, Vec::len)
        }

        /// 投入して、10 秒まで `poll` を繰り返し、`Complete` になることを確かめる。
        fn submit_and_wait(d: &MetalDevice, encoder: CommandEncoder) {
            let token = d.submit(encoder, &[]).expect("submit");
            let started = std::time::Instant::now();
            loop {
                match d.poll(token) {
                    CompletionState::Pending => {}
                    state => {
                        assert_eq!(state, CompletionState::Complete);
                        return;
                    }
                }
                assert!(
                    started.elapsed() < std::time::Duration::from_secs(10),
                    "submission did not complete"
                );
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }

        fn assert_invalid(result: Result<(), ContractError>, expected: &str) {
            match result {
                Err(ContractError::InvalidArgument(msg)) => assert_eq!(msg, expected),
                other => panic!("expected InvalidArgument {expected:?}, got {other:?}"),
            }
        }

        // BIND-9
        /// slot の昇順と違う順（5・1・3）で渡した 3 つの定数は、渡した順に依らず slot ごとの値が届く。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn constants_passed_out_of_slot_order_reach_their_own_slots() {
            let d = device();
            let p = three_pipeline(&d);
            let out = zeroed(&d, 16);
            let (a, b, c) = (
                11_u32.to_le_bytes(),
                22_u32.to_le_bytes(),
                33_u32.to_le_bytes(),
            );
            let mut e = d.create_encoder();
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &out, 0)],
                &[
                    ConstantBinding::new(5, &c),
                    ConstantBinding::new(1, &a),
                    ConstantBinding::new(3, &b),
                ],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            assert_eq!(records_of(&d, &e), 1);
            submit_and_wait(&d, e);
            assert_eq!(read_words(&d, &out, 3), vec![11, 22, 33]);
        }

        // BIND-29
        /// 空の定数を渡す `dispatch_ex`・`dispatch_checked` は `constant slot 3 is empty` で拒み、記録先の記録を変えない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn an_empty_constant_is_rejected_without_recording() {
            let d = device();
            let p = three_pipeline(&d);
            let out = zeroed(&d, 16);
            let (a, c) = (11_u32.to_le_bytes(), 33_u32.to_le_bytes());
            let consts = [
                ConstantBinding::new(1, &a),
                ConstantBinding::new(3, &[]),
                ConstantBinding::new(5, &c),
            ];
            let mut e = d.create_encoder();
            assert_invalid(
                d.dispatch_ex(
                    &mut e,
                    &p,
                    &[Binding::new(0, &out, 0)],
                    &consts,
                    [1, 1, 1],
                    [1, 1, 1],
                    &[],
                ),
                "constant slot 3 is empty",
            );
            assert_eq!(records_of(&d, &e), 0);
            // `dispatch_checked` は宣言の C6 が先に空の定数を照らすことがあるので、拒否の種類は `InvalidArgument` だけを照らす。
            let shape = [1_u64];
            let declared = [
                OperandSpec {
                    slot: 0,
                    dtype: DType::U32,
                    shape: &[4],
                    stride: &[],
                    alignment: 0,
                },
                OperandSpec {
                    slot: 1,
                    dtype: DType::U32,
                    shape: &shape,
                    stride: &[],
                    alignment: 0,
                },
                OperandSpec {
                    slot: 3,
                    dtype: DType::U32,
                    shape: &shape,
                    stride: &[],
                    alignment: 0,
                },
                OperandSpec {
                    slot: 5,
                    dtype: DType::U32,
                    shape: &shape,
                    stride: &[],
                    alignment: 0,
                },
            ];
            let r = d.dispatch_checked(
                &mut e,
                &p,
                &[Binding::new(0, &out, 0)],
                &consts,
                &declared,
                [1, 1, 1],
                [1, 1, 1],
                &[],
            );
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            assert_eq!(records_of(&d, &e), 0);
            // 空でない定数に直せば同じ記録先に記録でき、値が届く。
            let b = 22_u32.to_le_bytes();
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &out, 0)],
                &[
                    ConstantBinding::new(1, &a),
                    ConstantBinding::new(3, &b),
                    ConstantBinding::new(5, &c),
                ],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            assert_eq!(records_of(&d, &e), 1);
            submit_and_wait(&d, e);
            assert_eq!(read_words(&d, &out, 3), vec![11, 22, 33]);
        }

        // BIND-9
        /// 1 件ずつは上限以下（2048・2048・1 バイト）で合計が上限を超える定数を渡す `dispatch_ex` は
        /// 合計と上限の数を含む文（`constants total {合計} bytes exceeds the limit of {上限} bytes`）で拒み、
        /// 記録先の記録を変えない。直した入力は同じ記録先に記録できる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn constants_whose_total_exceeds_the_limit_are_rejected_without_recording() {
            let d = device();
            let p = three_pipeline(&d);
            let out = zeroed(&d, 16);
            let (big_a, big_b, one) = (vec![0_u8; 2048], vec![0_u8; 2048], [0_u8; 1]);
            let mut e = d.create_encoder();
            assert_invalid(
                d.dispatch_ex(
                    &mut e,
                    &p,
                    &[Binding::new(0, &out, 0)],
                    &[
                        ConstantBinding::new(1, &big_a),
                        ConstantBinding::new(3, &big_b),
                        ConstantBinding::new(5, &one),
                    ],
                    [1, 1, 1],
                    [1, 1, 1],
                    &[],
                ),
                &format!(
                    "constants total {} bytes exceeds the limit of {} bytes",
                    2048 + 2048 + 1,
                    super::super::max_constant_total_bytes()
                ),
            );
            assert_eq!(records_of(&d, &e), 0);
            let (a, b, c) = (
                11_u32.to_le_bytes(),
                22_u32.to_le_bytes(),
                33_u32.to_le_bytes(),
            );
            d.dispatch_ex(
                &mut e,
                &p,
                &[Binding::new(0, &out, 0)],
                &[
                    ConstantBinding::new(1, &a),
                    ConstantBinding::new(3, &b),
                    ConstantBinding::new(5, &c),
                ],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
            .expect("dispatch_ex");
            assert_eq!(records_of(&d, &e), 1);
            submit_and_wait(&d, e);
            assert_eq!(read_words(&d, &out, 3), vec![11, 22, 33]);
        }

        // BIND-26
        /// 4 バイトのバッファに offset 1000 を渡すと、`dispatch_ex` は offset の文、`dispatch_checked` は C4 の文で拒み、
        /// どちらも記録先の記録を変えない。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn a_binding_offset_past_the_buffer_is_rejected_by_both_entries() {
            let d = device();
            let p = three_pipeline(&d);
            let out = zeroed(&d, 4);
            let (a, b, c) = (
                1_u32.to_le_bytes(),
                2_u32.to_le_bytes(),
                3_u32.to_le_bytes(),
            );
            let consts = [
                ConstantBinding::new(1, &a),
                ConstantBinding::new(3, &b),
                ConstantBinding::new(5, &c),
            ];
            let mut e = d.create_encoder();
            assert_invalid(
                d.dispatch_ex(
                    &mut e,
                    &p,
                    &[Binding::new(0, &out, 1000)],
                    &consts,
                    [1, 1, 1],
                    [1, 1, 1],
                    &[],
                ),
                "binding slot 0 offset exceeds the buffer length",
            );
            assert_eq!(records_of(&d, &e), 0);
            let shape = [1_u64];
            let declared = [
                OperandSpec {
                    slot: 0,
                    dtype: DType::U32,
                    shape: &shape,
                    stride: &[],
                    alignment: 0,
                },
                OperandSpec {
                    slot: 1,
                    dtype: DType::U32,
                    shape: &shape,
                    stride: &[],
                    alignment: 0,
                },
                OperandSpec {
                    slot: 3,
                    dtype: DType::U32,
                    shape: &shape,
                    stride: &[],
                    alignment: 0,
                },
                OperandSpec {
                    slot: 5,
                    dtype: DType::U32,
                    shape: &shape,
                    stride: &[],
                    alignment: 0,
                },
            ];
            let r = d.dispatch_checked(
                &mut e,
                &p,
                &[Binding::new(0, &out, 1000)],
                &consts,
                &declared,
                [1, 1, 1],
                [1, 1, 1],
                &[],
            );
            assert!(
                matches!(&r, Err(ContractError::InvalidArgument(m)) if m.starts_with("C4:")),
                "{r:?}"
            );
            assert_eq!(records_of(&d, &e), 0);
        }
    }

    /// ロストの後のパイプラインの生成と、ロストの理由の Metal の device に触る試験（TASK-557）。模擬のロストと、試験のビルドだけの
    /// 差し込みでエラーの値を持たせた検出のロストの後に、パイプラインを作る口が返す値と、通知の理由と、検証の報告の受け口を照らす。
    #[cfg(all(test, feature = "fault-injection"))]
    mod lost_pipeline_device_tests {
        use super::super::DEVICE_LOSS_CODES;
        use super::*;
        use fandhe_silicon_core::execution::{DType, MslMathMode};
        use fandhe_silicon_core::fault::{HookFault, inject};
        #[cfg(feature = "artifact-inspection")]
        use std::path::Path;

        /// 各スレッドが `out[0]` に 1 を足す。`out` の先頭の 1 語だけを使う。
        const COUNT: &str = "#include <metal_stdlib>\n\
            using namespace metal;\n\
            kernel void count(device atomic_uint* out [[buffer(0)]]) {\n\
                atomic_fetch_add_explicit(out, 1u, memory_order_relaxed);\n\
            }\n";

        type Seen<T> = Arc<Mutex<Vec<T>>>;

        fn new_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        /// `COUNT` の入力。
        fn count() -> PipelineInput<'static> {
            PipelineInput::Msl {
                source: COUNT,
                entry_point: "count",
            }
        }

        fn lose(device: &MetalDevice, reason: DeviceLostReason) {
            inject(device.fault_hooks(), HookFault::DeviceLost(reason)).expect("loss");
        }

        fn lost(generation: u64) -> Result<(), ContractError> {
            Err(ContractError::DeviceLost { generation })
        }

        /// パイプラインの表の件数と次の識別子。
        fn pipelines_of(device: &MetalDevice) -> (usize, u64) {
            let pipelines = device.lock_pipelines();
            (
                pipelines.map.len(),
                pipelines.next_id.load(Ordering::SeqCst),
            )
        }

        /// ロストの通知が受けた理由と、検証の報告の受け口が受けた値を、それぞれ呼ばれた順に溜める。
        fn watch(device: &MetalDevice) -> (Seen<DeviceLostReason>, Seen<ContractError>) {
            let notified: Seen<DeviceLostReason> = Arc::default();
            let sink = Arc::clone(&notified);
            DeviceLostNotify::set_lost_callback(
                device,
                Box::new(move |reason| sink.lock().unwrap().push(reason)),
            );
            let reports: Seen<ContractError> = Arc::default();
            let sink = Arc::clone(&reports);
            ValidationIntake::set_validation_callback(
                device,
                Box::new(move |error| sink.lock().unwrap().push(error)),
            );
            (notified, reports)
        }

        /// 検証の報告の受け口に登録した関数が呼ばれておらず、届けた数と届けなかった数が 0。
        fn assert_no_report(device: &MetalDevice, reports: &Seen<ContractError>) {
            assert!(reports.lock().unwrap().is_empty());
            assert_eq!(device.validation.delivered_count(), 0);
            assert_eq!(device.validation.undelivered_count(), 0);
        }

        /// `token` の投入の未回収の列の全部のコマンドバッファに、エラーの値 `code` を持たせる。
        fn inject_code(device: &MetalDevice, token: SubmitToken, code: isize) {
            let subs = device.lock_submissions();
            let group = subs
                .pending
                .get(&token.sequence)
                .expect("the submission is still in the table");
            let mut injected = device.injected_errors.lock().unwrap();
            for buffer in group {
                injected.push((buffer.clone(), code));
            }
        }

        // ERR-55
        /// 模擬のロストの後は、`create_pipeline` が、`COUNT` の `Msl`・MSL でないソースの `Msl`・`MslSpecialized`・
        /// `MslWithOptions`・`CudaC`・`Wgsl` と、重複した slot のどれにも、呼んだ時点の世代の `DeviceLost` を返し、パイプラインの
        /// 表を変えない。引数の宣言が合う `create_pipeline_checked`、要求の宣言が空の `create_pipeline_with_requirements`、
        /// `Device::compute` から得た `create_pipeline` も同じ。2 回繰り返しても同じで、世代は変わらない。ロストの前は、
        /// `CudaC` は `ArtifactRejected`、重複した slot は `InvalidArgument` で拒まれる。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn create_pipeline_after_a_simulated_loss_returns_device_lost_before_the_input_checks() {
            let d = new_device();
            let layout = BindingLayout::new(vec![0]);
            let duplicated = BindingLayout::new(vec![0, 0]);
            let cuda = || PipelineInput::CudaC {
                source: "",
                entry_point: "count",
            };
            assert!(matches!(
                d.create_pipeline(cuda(), &layout),
                Err(ContractError::ArtifactRejected {
                    kind: "unsupported-input",
                    ..
                })
            ));
            assert_eq!(
                d.create_pipeline(count(), &duplicated).map(|_| ()),
                Err(ContractError::InvalidArgument(
                    "duplicate slot in binding layout: 0".into()
                ))
            );
            d.create_pipeline(count(), &layout)
                .expect("pipeline before the loss");
            let before = pipelines_of(&d);

            lose(&d, DeviceLostReason::Unknown);
            let generation = d.generation();
            let shape = [1_u64];
            let stride = [1_i64];
            let declared = [OperandSpec {
                slot: 0,
                dtype: DType::U32,
                shape: &shape,
                stride: &stride,
                alignment: 4,
            }];

            for _ in 0..2 {
                for input in [
                    count(),
                    PipelineInput::Msl {
                        source: "not msl",
                        entry_point: "count",
                    },
                    PipelineInput::MslSpecialized {
                        source: COUNT,
                        entry_point: "count",
                        function_constants: &[],
                    },
                    PipelineInput::MslWithOptions {
                        source: COUNT,
                        entry_point: "count",
                        math_mode: MslMathMode::Safe,
                    },
                    cuda(),
                    PipelineInput::Wgsl {
                        source: "",
                        entry_point: "count",
                    },
                ] {
                    assert_eq!(
                        d.create_pipeline(input, &layout).map(|_| ()),
                        lost(generation)
                    );
                }
                assert_eq!(
                    d.create_pipeline(count(), &duplicated).map(|_| ()),
                    lost(generation)
                );
                assert_eq!(
                    d.create_pipeline_checked(count(), &layout, &declared)
                        .map(|_| ()),
                    lost(generation)
                );
                assert_eq!(
                    d.create_pipeline_with_requirements(count(), &layout, &[])
                        .map(|_| ()),
                    lost(generation)
                );
                let compute = (&d as &dyn Device).compute().expect("compute");
                assert_eq!(
                    compute.create_pipeline(count(), &layout).map(|_| ()),
                    lost(generation)
                );
                assert_eq!(d.generation(), generation);
            }
            assert_eq!(pipelines_of(&d), before);
        }

        // ERR-34
        /// 検証の報告を模す差し込みは `UnsupportedExtensionDefault` を返し、ロストせず、世代も変わらず、その後の
        /// `create_pipeline` が通る。理由に `Unknown`・`ValidationError` を指定した模擬のロストは、その理由で通知が 1 回呼ばれ、
        /// 世代が進む。差し込みでエラーの値を持たせた検出のロストは、`DEVICE_LOSS_CODES` のどの値でも `Unknown` で通知が
        /// 1 回呼ばれ、世代が進む。どちらのロストでも、検証の報告の受け口に登録した関数は呼ばれず、届けた数と届けなかった数は 0 で、
        /// その後の `create_pipeline` は、重複した slot にも、呼んだ時点の世代の `DeviceLost` を返し、その呼び出しの後も
        /// 受け口の関数は呼ばれず、2 つの数は 0 のまま。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn only_a_simulated_loss_given_the_reason_notifies_validation_error() {
            let layouts = [BindingLayout::new(vec![0]), BindingLayout::new(vec![0, 0])];
            let layout = &layouts[0];
            for reason in [
                DeviceLostReason::Unknown,
                DeviceLostReason::ValidationError("injected".into()),
            ] {
                let d = new_device();
                let (notified, reports) = watch(&d);
                let before = d.generation();
                assert_eq!(
                    inject(
                        d.fault_hooks(),
                        HookFault::ValidationReport("injected".into())
                    ),
                    Err(ContractError::UnsupportedExtensionDefault {
                        op: "simulate_validation_report"
                    })
                );
                assert_eq!(d.generation(), before);
                assert!(notified.lock().unwrap().is_empty());
                d.create_pipeline(count(), layout)
                    .expect("pipeline after the report");

                lose(&d, reason.clone());
                assert_eq!(*notified.lock().unwrap(), vec![reason]);
                assert!(d.generation() > before);
                assert_no_report(&d, &reports);
                for layout in &layouts {
                    assert_eq!(
                        d.create_pipeline(count(), layout).map(|_| ()),
                        lost(d.generation())
                    );
                }
                assert_no_report(&d, &reports);
            }
            for code in DEVICE_LOSS_CODES {
                let d = new_device();
                let (notified, reports) = watch(&d);
                let before = d.generation();
                let token = d.submit(d.create_encoder(), &[]).expect("submit");
                inject_code(&d, token, code);
                assert_eq!(d.poll(token), CompletionState::Lost, "{code}");
                assert_eq!(
                    *notified.lock().unwrap(),
                    vec![DeviceLostReason::Unknown],
                    "{code}"
                );
                assert!(d.generation() > before, "{code}");
                assert_no_report(&d, &reports);
                for layout in &layouts {
                    assert_eq!(
                        d.create_pipeline(count(), layout).map(|_| ()),
                        lost(d.generation()),
                        "{code}"
                    );
                }
                assert_no_report(&d, &reports);
            }
        }

        // ERR-55
        /// 模擬のロストの後は、`compile_and_write_binary_archive`・`create_pipeline_from_archive_path`・
        /// `create_pipeline_checked_from_metallib` が、相対パスと重複した slot の入力にも、呼んだ時点の世代の `DeviceLost` を返し、
        /// パイプラインの表を変えない。2 回繰り返しても同じで、世代は変わらない。ロストの前は、同じ入力が `InvalidArgument` で
        /// 拒まれる。
        #[cfg(feature = "artifact-inspection")]
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn artifact_entries_after_a_simulated_loss_return_device_lost() {
            let d = new_device();
            let hooks = d.artifact_hooks().expect("artifact hooks");
            let relative = Path::new("relative.metallib");
            let shape = [1_u64];
            let stride = [1_i64];
            let spec = OperandSpec {
                slot: 0,
                dtype: DType::U32,
                shape: &shape,
                stride: &stride,
                alignment: 4,
            };
            let duplicated = [spec, spec];
            let write = || {
                hooks
                    .compile_and_write_binary_archive(COUNT, "count", MslMathMode::Safe, relative)
                    .map(|_| ())
            };
            let archive = || {
                hooks
                    .create_pipeline_from_archive_path(
                        COUNT,
                        "count",
                        MslMathMode::Safe,
                        relative,
                        true,
                    )
                    .map(|_| ())
            };
            let metallib = || {
                hooks
                    .create_pipeline_checked_from_metallib(relative, "count", &duplicated)
                    .map(|_| ())
            };
            assert_eq!(
                write(),
                Err(ContractError::InvalidArgument(
                    "artifact path must be absolute".into()
                ))
            );
            assert_eq!(
                archive(),
                Err(ContractError::InvalidArgument(
                    "artifact path must be absolute".into()
                ))
            );
            assert_eq!(
                metallib(),
                Err(ContractError::InvalidArgument(
                    "duplicate slot in binding layout: 0".into()
                ))
            );
            let before = pipelines_of(&d);

            lose(&d, DeviceLostReason::Unknown);
            let generation = d.generation();
            for _ in 0..2 {
                assert_eq!(write(), lost(generation));
                assert_eq!(archive(), lost(generation));
                assert_eq!(metallib(), lost(generation));
                assert_eq!(d.generation(), generation);
            }
            assert_eq!(pipelines_of(&d), before);
        }

        // ART-31・ART-32
        /// 模擬のロストの後は、`create_pipeline_checked_from_archive_path` が、相対パスと重複した slot の入力にも、
        /// 呼んだ時点の世代の `DeviceLost` を返し、表を変えない。ロストの前は、同じ入力が `InvalidArgument` で拒まれる。
        #[cfg(feature = "artifact-inspection")]
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn declared_archive_entry_after_a_simulated_loss_returns_device_lost() {
            let d = new_device();
            let hooks = d.artifact_hooks().expect("artifact hooks");
            let relative = Path::new("relative.archive");
            let shape = [1_u64];
            let stride = [1_i64];
            let spec = OperandSpec {
                slot: 0,
                dtype: DType::U32,
                shape: &shape,
                stride: &stride,
                alignment: 4,
            };
            let duplicated = [spec, spec];
            let single = [spec];
            let call = |path: &Path, declared: &[OperandSpec<'_>]| {
                hooks
                    .create_pipeline_checked_from_archive_path(
                        COUNT,
                        "count",
                        MslMathMode::Safe,
                        path,
                        true,
                        declared,
                    )
                    .map(|_| ())
            };
            assert_eq!(
                call(relative, &single),
                Err(ContractError::InvalidArgument(
                    "artifact path must be absolute".into()
                ))
            );
            assert_eq!(
                call(relative, &duplicated),
                Err(ContractError::InvalidArgument(
                    "duplicate slot in binding layout: 0".into()
                ))
            );
            let before = pipelines_of(&d);

            lose(&d, DeviceLostReason::Unknown);
            let generation = d.generation();
            for _ in 0..2 {
                assert_eq!(call(relative, &single), lost(generation));
                assert_eq!(call(relative, &duplicated), lost(generation));
                assert_eq!(d.generation(), generation);
            }
            assert_eq!(pipelines_of(&d), before);
        }
    }

    /// `pending_release_count` の device の要る試験（TASK-320 の 1/3）。門で止めた投入が参照するバッファを `free` した後の数を、
    /// 公開の口で読む。コマンドバッファの状態を見る周回は 5 秒（`WAIT_LIMIT`）の期限を持つ。門を仕込んでからの照らしは、
    /// `GATE_EXPIRY` の半分より短い間に終える。
    #[cfg(all(test, feature = "fault-injection"))]
    mod pending_release_count_device_tests {
        use super::super::GATE_EXPIRY;
        use super::*;
        use fandhe_silicon_core::fault::{HookFault, inject};
        use std::time::{Duration, Instant};

        const LEN: u64 = 64;
        const WAIT_LIMIT: Duration = Duration::from_secs(5);

        fn new_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn usage() -> BufferUsage {
            BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        /// 公開の口 `MemoryOps::pending_release_count` の値。
        fn count(device: &MetalDevice) -> Option<u64> {
            MemoryOps::pending_release_count(device)
        }

        /// 門を仕込み、`buffers` の全体を順に 0 で埋める記録を 1 つの投入で流す。
        fn gated_clear(device: &MetalDevice, buffers: &[&BufferHandle]) -> SubmitToken {
            assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
            let mut enc = device.create_encoder();
            for buffer in buffers {
                device
                    .clear_buffer(&mut enc, buffer, 0, LEN)
                    .expect("clear");
            }
            device.submit(enc, &[]).expect("submit")
        }

        /// 投入済みの表の全部のコマンドバッファの状態が `Completed` になるまで見る。回収の点を呼ばない。
        fn wait_until_command_buffers_complete(device: &MetalDevice) {
            let groups: Vec<Vec<CommandBuffer>> = device
                .lock_submissions()
                .pending
                .values()
                .cloned()
                .collect();
            let deadline = Instant::now() + WAIT_LIMIT;
            while !groups
                .iter()
                .flatten()
                .all(|buffer| buffer.status() == MTLCommandBufferStatus::Completed)
            {
                assert!(
                    Instant::now() < deadline,
                    "command buffers did not complete"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        // MEM-12
        /// 門で止めた 1 つの投入が参照する 2 つのバッファを `free` すると、数は `Some(1)`・`Some(2)` と 1 つずつ増える。
        /// 投入が参照しないバッファの `free` は数を変えない。門を開けてコマンドバッファが完了しても、数を 2 回読んでどちらも
        /// `Some(2)` のままで、`poll` が `Complete` を返した後は `Some(0)`。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn each_freed_buffer_of_a_gated_submission_is_counted_until_reclaim() {
            let device = new_device();
            assert_eq!(count(&device), Some(0));
            let first = device.allocate(LEN, usage()).expect("allocate");
            let second = device.allocate(LEN, usage()).expect("allocate");
            let unused = device.allocate(LEN, usage()).expect("allocate");
            let started = Instant::now();
            let token = gated_clear(&device, &[&first, &second]);
            device.free(unused);
            assert_eq!(count(&device), Some(0));
            device.free(first);
            assert_eq!(count(&device), Some(1));
            device.free(second);
            assert_eq!(count(&device), Some(2));
            assert_eq!(device.poll(token), CompletionState::Pending);
            assert_eq!(count(&device), Some(2));
            let elapsed = started.elapsed();
            assert!(elapsed < GATE_EXPIRY / 2, "elapsed {elapsed:?}");
            assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
            wait_until_command_buffers_complete(&device);
            assert_eq!(count(&device), Some(2));
            assert_eq!(count(&device), Some(2));
            assert_eq!(device.poll(token), CompletionState::Complete);
            assert_eq!(count(&device), Some(0));
        }
    }

    /// 解放の保留の数の上限・上限を超える負荷・回収の点の device の要る試験（TASK-320 の 2/3）。
    /// `poll` をくり返す待ちと、コマンドバッファの状態を見る周回と、`wait_blocking` に渡す期限は、どれも 5 秒（`WAIT_LIMIT`）。
    #[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]
    mod release_backlog_device_tests {
        use super::super::GATE_EXPIRY;
        use super::*;
        use fandhe_silicon_core::fault::{HookFault, inject};
        use std::collections::VecDeque;
        use std::time::{Duration, Instant};

        const LEN: u64 = 64;
        const WAIT_LIMIT: Duration = Duration::from_secs(5);
        const WINDOW: usize = 8;
        const ROUNDS: usize = 10_000;
        const ROUNDS_LIMIT: Duration = Duration::from_secs(120);
        const HELD: usize = 32;

        fn new_device() -> MetalDevice {
            let device = MTLCreateSystemDefaultDevice().expect("default device");
            let queue = device.newCommandQueue().expect("queue");
            MetalDevice::new(
                __backend_next_device_id().expect("id"),
                take_next(&NEXT_GENERATION).expect("generation"),
                String::new(),
                LimitsTable {
                    max_buffer_bytes: 1 << 20,
                    max_dispatch_dims: [u32::MAX; 3],
                    max_texture_size: MAX_TEXTURE_SIZE,
                },
                device,
                queue,
            )
        }

        fn usage() -> BufferUsage {
            BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
        }

        /// 公開の口 `MemoryOps::pending_release_count` の値。
        fn count(device: &MetalDevice) -> Option<u64> {
            MemoryOps::pending_release_count(device)
        }

        /// 投入済みの表の件数。
        fn submissions(device: &MetalDevice) -> usize {
            device.lock_submissions().pending.len()
        }

        /// `buffer` の全体を 0 で埋める記録を 1 つの投入で流す。
        fn clear(device: &MetalDevice, buffer: &BufferHandle) -> SubmitToken {
            let mut enc = device.create_encoder();
            device
                .clear_buffer(&mut enc, buffer, 0, LEN)
                .expect("clear");
            device.submit(enc, &[]).expect("submit")
        }

        /// 門を仕込んでから `clear` を流す。
        fn gated_clear(device: &MetalDevice, buffer: &BufferHandle) -> SubmitToken {
            assert_eq!(inject(device.fault_hooks(), HookFault::ArmGate), Ok(()));
            clear(device, buffer)
        }

        fn open(device: &MetalDevice) {
            assert_eq!(inject(device.fault_hooks(), HookFault::OpenGate), Ok(()));
        }

        /// `poll` を 1 ms 間隔でくり返し、`Complete` になるまで待つ。
        fn poll_until_complete(device: &MetalDevice, token: SubmitToken) {
            let deadline = Instant::now() + WAIT_LIMIT;
            loop {
                match device.poll(token) {
                    CompletionState::Complete => return,
                    CompletionState::Pending => {}
                    other => panic!("unexpected completion state: {other:?}"),
                }
                assert!(Instant::now() < deadline, "submission did not complete");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        /// 投入済みの表の全部のコマンドバッファの状態が `Completed` になるまで見る。回収の点を呼ばない。
        fn wait_until_command_buffers_complete(device: &MetalDevice) {
            let groups: Vec<Vec<CommandBuffer>> = device
                .lock_submissions()
                .pending
                .values()
                .cloned()
                .collect();
            let deadline = Instant::now() + WAIT_LIMIT;
            while !groups
                .iter()
                .flatten()
                .all(|buffer| buffer.status() == MTLCommandBufferStatus::Completed)
            {
                assert!(
                    Instant::now() < deadline,
                    "command buffers did not complete"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        // MEM-11
        /// 同時に未完了の投入を 8 件までに保って、確保・0 埋めの投入・`free` を 10,000 回くり返す。
        /// 各回の後に、`pending_release_count` は解放の保留の一覧の長さと同じ `Some` の値で 9 以下、投入済みの表の件数も 9 以下。
        /// くり返しの間の投入済みの表の件数の最大は 1 以上。
        /// 残りの印を待ち、最後の印に `poll` を 1 回呼んだ後は `Some(0)` で、投入済みの表は 0。2 つの最大を 1 行で標準出力に出す。
        /// 各回の初めに、始めからの経過が 120 秒より短いことを照らす。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn the_backlog_stays_within_nine_over_ten_thousand_rounds_and_ends_at_zero() {
            let device = new_device();
            let started = Instant::now();
            let mut window: VecDeque<SubmitToken> = VecDeque::new();
            let mut max_pending = 0u64;
            let mut max_submissions = 0usize;
            for _ in 0..ROUNDS {
                assert!(started.elapsed() < ROUNDS_LIMIT, "rounds took too long");
                if window.len() == WINDOW {
                    let oldest = window.pop_front().expect("oldest");
                    poll_until_complete(&device, oldest);
                }
                let buffer = device.allocate(LEN, usage()).expect("allocate");
                window.push_back(clear(&device, &buffer));
                device.free(buffer);
                let pending = count(&device).expect("count");
                assert_eq!(
                    pending,
                    u64::try_from(device.test_pending_release_count()).expect("len")
                );
                assert!(pending <= 9, "pending release count {pending}");
                let held = submissions(&device);
                assert!(held <= 9, "submissions {held}");
                max_pending = max_pending.max(pending);
                max_submissions = max_submissions.max(held);
            }
            assert!(max_submissions >= 1, "max submissions {max_submissions}");
            let last = *window.back().expect("last");
            while let Some(token) = window.pop_front() {
                poll_until_complete(&device, token);
            }
            assert_eq!(device.poll(last), CompletionState::Complete);
            assert_eq!(count(&device), Some(0));
            assert_eq!(submissions(&device), 0);
            println!("max_pending_release_count={max_pending} max_submissions={max_submissions}");
        }

        // MEM-14
        /// 32 個を確保してから、バッファごとに門を仕込んで 0 埋めを投入し、`free` する。32 回の投入と `free` は
        /// 門を仕込み始めてから `GATE_EXPIRY` の半分より短い間に終わり、どの投入も成功し、`pending_release_count` は `Some(32)`、
        /// どの印の `poll` も `Pending`、もう 1 回読んでも `Some(32)` で、ここまでも同じ間に終わる。
        /// 門を開けて全部の印を `Complete` まで待ち、最後の印に `poll` を 1 回呼んだ後は `Some(0)`。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn more_than_nine_unfinished_submissions_are_held_without_waiting() {
            let device = new_device();
            let buffers: Vec<BufferHandle> = (0..HELD)
                .map(|_| device.allocate(LEN, usage()).expect("allocate"))
                .collect();
            assert_eq!(count(&device), Some(0));
            let started = Instant::now();
            let mut tokens = Vec::with_capacity(HELD);
            for buffer in buffers {
                tokens.push(gated_clear(&device, &buffer));
                device.free(buffer);
            }
            let elapsed = started.elapsed();
            assert!(elapsed < GATE_EXPIRY / 2, "elapsed {elapsed:?}");
            assert_eq!(count(&device), Some(HELD as u64));
            for token in &tokens {
                assert_eq!(device.poll(*token), CompletionState::Pending);
            }
            assert_eq!(count(&device), Some(HELD as u64));
            let elapsed = started.elapsed();
            assert!(elapsed < GATE_EXPIRY / 2, "elapsed {elapsed:?}");
            open(&device);
            for token in &tokens {
                poll_until_complete(&device, *token);
            }
            let last = *tokens.last().expect("last");
            assert_eq!(device.poll(last), CompletionState::Complete);
            assert_eq!(count(&device), Some(0));
        }

        /// 回収の点として呼ぶ 1 つの呼び出し。
        #[derive(Debug, Clone, Copy)]
        enum Point {
            Submit,
            Poll,
            PollEx,
            WaitBlocking,
            Allocate,
        }

        // MEM-15
        /// `submit`・`poll`・`poll_ex`・`wait_blocking`・`allocate` の 5 通りに、新しい device で、門で止めた 0 埋めの投入の
        /// バッファを `free` すると `Some(1)`。門を開け、投入のコマンドバッファの状態が完了になるまで見て、50 ms 眠った後も
        /// `Some(1)`。その 1 つを呼ぶと、`submit` と `allocate` は成功、`poll` と `poll_ex` は `Complete`、
        /// `wait_blocking` は `Ok(())` を返し、呼んだ後は 5 通りとも `Some(0)`。
        #[test]
        #[ignore = "touches the Metal device; run only in a dedicated device session"]
        fn held_buffers_are_released_by_each_of_the_five_calls() {
            for point in [
                Point::Submit,
                Point::Poll,
                Point::PollEx,
                Point::WaitBlocking,
                Point::Allocate,
            ] {
                let device = new_device();
                let buffer = device.allocate(LEN, usage()).expect("allocate");
                let armed = Instant::now();
                let token = gated_clear(&device, &buffer);
                device.free(buffer);
                assert_eq!(count(&device), Some(1), "{point:?} {:?}", armed.elapsed());
                open(&device);
                wait_until_command_buffers_complete(&device);
                std::thread::sleep(Duration::from_millis(50));
                let encoder = device.create_encoder();
                assert_eq!(count(&device), Some(1), "{point:?} {:?}", armed.elapsed());
                match point {
                    Point::Submit => {
                        device.submit(encoder, &[]).expect("submit");
                    }
                    Point::Poll => {
                        assert_eq!(device.poll(token), CompletionState::Complete);
                    }
                    Point::PollEx => {
                        assert_eq!(device.poll_ex(token), CompletionStateEx::Complete);
                    }
                    Point::WaitBlocking => {
                        assert_eq!(device.wait_blocking(token, Some(WAIT_LIMIT)), Ok(()));
                    }
                    Point::Allocate => {
                        device.allocate(LEN, usage()).expect("allocate");
                    }
                }
                assert_eq!(count(&device), Some(0), "{point:?} {:?}", armed.elapsed());
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub use imp::MetalDeviceProvider;

#[cfg(all(target_os = "macos", feature = "fault-injection"))]
pub use imp::{MetalCommandQueueNoneProvider, MetalDefaultDeviceNoneProvider, request_call_count};

#[cfg(test)]
mod pending_release_tests {
    use super::BufState::{Done, Failed, Running};
    use super::{
        BufState, CompletionState, GroupState, InFlightUses, PendingReleases, Submissions,
        group_state_of,
    };

    #[allow(clippy::ptr_arg)] // `Submissions<Vec<_>>` の分類関数は `&Vec` を受ける
    fn classify(group: &Vec<BufState>) -> GroupState {
        group_state_of(group.iter().copied())
    }

    /// watermark と、(通し番号, コマンドバッファ 1 つの状態) の列から投入済みの表を作る。
    fn table(watermark: u64, groups: &[(u64, BufState)]) -> Submissions<Vec<BufState>> {
        let mut subs = Submissions::new();
        subs.watermark = watermark;
        for (sequence, state) in groups {
            subs.pending.insert(*sequence, vec![*state]);
        }
        subs.next_sequence = groups
            .last()
            .map_or(watermark, |(sequence, _)| *sequence)
            .saturating_add(1);
        subs
    }

    /// どれも終わっていない間に、渡した順に足した組。
    fn uses(sequences: &[u64]) -> InFlightUses {
        let mut uses = InFlightUses::default();
        for sequence in sequences {
            uses.add(*sequence, |_| false);
        }
        uses
    }

    /// 表の今の状態での使用中の判定。
    fn in_use(subs: &Submissions<Vec<BufState>>, uses: &InFlightUses) -> bool {
        uses.in_use(|sequence| subs.is_finished(sequence, classify))
    }

    #[test]
    fn an_empty_list_takes_nothing() {
        let mut list: PendingReleases<&str> = PendingReleases::new();
        assert!(list.take_finished(|_| true).is_empty());
        assert_eq!(list.len(), 0);
    }

    #[test]
    fn pushed_items_are_counted() {
        let mut list = PendingReleases::new();
        list.push(uses(&[1]), "a");
        list.push(uses(&[2]), "b");
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn only_finished_items_are_taken_in_pushed_order_and_the_rest_keep_their_order() {
        let mut list = PendingReleases::new();
        for (seq, name) in [(1, "a"), (2, "b"), (3, "c"), (4, "d"), (5, "e")] {
            list.push(uses(&[seq]), name);
        }
        let taken = list.take_finished(|seq| seq % 2 == 1);
        assert_eq!(taken, vec!["a", "c", "e"]);
        assert_eq!(list.len(), 2);
        let rest = list.take_finished(|_| true);
        assert_eq!(rest, vec!["b", "d"]);
    }

    #[test]
    fn nothing_is_taken_when_none_is_finished_and_all_when_all_are() {
        let mut list = PendingReleases::new();
        list.push(uses(&[1]), "a");
        list.push(uses(&[2]), "b");
        assert!(list.take_finished(|_| false).is_empty());
        assert_eq!(list.len(), 2);
        assert_eq!(list.take_finished(|_| true), vec!["a", "b"]);
        assert_eq!(list.len(), 0);
    }

    #[test]
    fn a_second_take_does_not_return_items_taken_before() {
        let mut list = PendingReleases::new();
        list.push(uses(&[1]), "a");
        list.push(uses(&[2]), "b");
        assert_eq!(list.take_finished(|seq| seq == 1), vec!["a"]);
        assert!(list.take_finished(|seq| seq == 1).is_empty());
        assert_eq!(list.len(), 1);
    }

    /// `is_finished` は番号 1 つの答え。その番号だけを使ったバッファは、先の番号が走っていても使用中ではない。
    /// 走っている番号も使ったバッファは、後の番号が完了・失敗していても使用中。
    #[test]
    fn a_running_use_keeps_the_buffer_in_use_and_unrelated_submissions_do_not() {
        let subs = table(0, &[(1, Running), (2, Done), (3, Failed)]);
        assert!(!subs.is_finished(1, classify));
        assert!(subs.is_finished(2, classify));
        assert!(subs.is_finished(3, classify));
        for alone in [uses(&[2]), uses(&[3]), uses(&[2, 3])] {
            assert!(!in_use(&subs, &alone), "{alone:?}");
        }
        for shared in [uses(&[1]), uses(&[1, 2]), uses(&[1, 3]), uses(&[1, 2, 3])] {
            assert!(in_use(&subs, &shared), "{shared:?}");
        }
        assert!(!in_use(&subs, &InFlightUses::default()));
    }

    /// 2 つの投入が使うバッファは、どちらが先に終わっても、両方が終わるまで使用中。番号ごとの状態の答えは変わらない。
    #[test]
    fn a_buffer_shared_by_two_submissions_is_in_use_until_both_finish() {
        let shared = uses(&[1, 2]);
        for end in [Done, Failed] {
            let ended = match end {
                Done => CompletionState::Complete,
                _ => CompletionState::Lost,
            };
            for (states, expected) in [
                ([Running, Running], true),
                ([Running, end], true),
                ([end, Running], true),
                ([end, end], false),
            ] {
                let mut subs = table(0, &[(1, states[0]), (2, states[1])]);
                assert_eq!(in_use(&subs, &shared), expected, "{states:?}");
                let before: Vec<_> = [1, 2].map(|s| subs.state_of(s, classify)).into();
                assert_eq!(
                    before,
                    states.map(|s| if s == Running {
                        CompletionState::Pending
                    } else {
                        ended
                    })
                );
                // 回収は使用中の答えも番号ごとの状態の答えも変えない。
                subs.reclaim(classify);
                assert_eq!(in_use(&subs, &shared), expected, "{states:?}");
                let after: Vec<_> = [1, 2].map(|s| subs.state_of(s, classify)).into();
                assert_eq!(after, before, "{states:?}");
            }
        }
    }

    /// 1 つの列に走っているコマンドバッファが残っていれば、その番号は終わっていない。
    #[test]
    fn a_group_with_one_running_command_buffer_is_not_finished() {
        let mut subs = table(0, &[(1, Done)]);
        assert!(subs.is_finished(1, classify));
        subs.pending.insert(1, vec![Done, Running]);
        assert!(!subs.is_finished(1, classify));
        assert!(in_use(&subs, &uses(&[1])));
    }

    #[test]
    fn is_finished_is_true_at_or_below_the_watermark_and_for_the_failed_set_without_reclaiming() {
        let mut subs = table(3, &[]);
        subs.failed.insert(3);
        subs.next_sequence = 5;
        assert!(subs.is_finished(1, classify));
        assert!(subs.is_finished(2, classify));
        assert!(subs.is_finished(3, classify));
        assert_eq!(subs.watermark, 3);
        assert!(subs.pending.is_empty());
    }

    /// 表にも watermark 以下にも無い番号は状態が分からないので、終わっていないとして扱う。間の空いた番号も番号ごとに答える。
    #[test]
    fn an_unknown_sequence_counts_as_unfinished() {
        let subs = table(2, &[(4, Done), (7, Running), (9, Done)]);
        for (sequence, finished) in [
            (0, false),
            (1, true),
            (2, true),
            (3, false),
            (4, true),
            (7, false),
            (9, true),
            (10, false),
            (u64::MAX, false),
        ] {
            assert_eq!(subs.is_finished(sequence, classify), finished, "{sequence}");
            assert_eq!(in_use(&subs, &uses(&[sequence])), !finished, "{sequence}");
        }
        assert!(!in_use(&subs, &uses(&[2, 4, 9])));
    }

    /// 足すときに終わった番号を外し、走っている番号は残す。同じ番号は 1 つだけ持つ。
    #[test]
    fn adding_a_use_drops_finished_ones_and_keeps_running_ones() {
        let subs = table(1, &[(2, Running), (3, Done), (4, Failed), (5, Running)]);
        let mut buffer = uses(&[1, 2, 3, 4]);
        for _ in 0..2 {
            buffer.add(5, |sequence| subs.is_finished(sequence, classify));
            assert_eq!(buffer, uses(&[2, 5]));
        }
    }

    /// 走っている投入を最大 3 件に保って 10,000 回使っても、番号の組は 3 件を超えない。
    #[test]
    fn the_uses_do_not_grow_with_the_number_of_submissions() {
        let mut subs = table(0, &[]);
        let mut buffer = InFlightUses::default();
        for sequence in 1..=10_000_u64 {
            subs.pending.insert(sequence, vec![Running]);
            subs.next_sequence = sequence + 1;
            buffer.add(sequence, |used| subs.is_finished(used, classify));
            assert!(buffer.sequences.len() <= 3, "{buffer:?}");
            if sequence > 2 {
                subs.pending.insert(sequence - 2, vec![Done]);
            }
            subs.reclaim(classify);
        }
        assert_eq!(buffer, uses(&[9_998, 9_999, 10_000]));
        assert!(in_use(&subs, &buffer));
    }

    /// 保留の項目は、自分が使った投入だけを待つ。読むだけの投入のうち後の 1 つが終わっても残り、関係の無い投入は待たない。
    #[test]
    fn held_items_wait_for_their_own_submissions_only() {
        let mut list = PendingReleases::new();
        list.push(uses(&[1, 2]), "shared");
        list.push(uses(&[2]), "second only");
        list.push(uses(&[1]), "first only");
        let mut subs = table(0, &[(1, Running), (2, Done), (3, Running)]);
        let taken = list.take_finished(|sequence| subs.is_finished(sequence, classify));
        assert_eq!(taken, vec!["second only"]);
        assert_eq!(list.len(), 2);
        subs.pending.insert(1, vec![Done]);
        let taken = list.take_finished(|sequence| subs.is_finished(sequence, classify));
        assert_eq!(taken, vec!["shared", "first only"]);
        assert_eq!(list.len(), 0);
    }
}

/// 解放の保留の一覧の数え方の、device に触らない試験（TASK-320）。
#[cfg(test)]
mod pending_release_count_tests {
    use super::{InFlightUses, PendingReleases};

    /// 通し番号 1 つの組。
    fn used_by(sequence: u64) -> InFlightUses {
        let mut uses = InFlightUses::default();
        uses.add(sequence, |_| false);
        uses
    }

    #[test]
    fn each_held_buffer_counts_once_even_for_the_same_submission() {
        let mut list = PendingReleases::new();
        list.push(used_by(7), "a");
        list.push(used_by(7), "b");
        list.push(used_by(8), "c");
        assert_eq!(list.len(), 3);
        assert_eq!(list.take_finished(|sequence| sequence == 7), vec!["a", "b"]);
        assert_eq!(list.len(), 1);
        assert_eq!(list.take_finished(|_| true), vec!["c"]);
        assert_eq!(list.len(), 0);
    }
}

#[cfg(test)]
mod precheck_tests {
    //! device に触らない検査の固定（どの OS でも流れる）。
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU8;

    const DEVICE_ID: u64 = 7;
    const GENERATION: u64 = 3;
    /// 登録の表の試験で使う、今の世代と登録の世代（同じ値）。
    const GEN: u64 = 0;

    fn semaphore() -> ImportedSemaphoreHandle {
        ImportedSemaphoreHandle::__backend_new(1)
    }

    fn token(generation: u64, device_id: u64) -> SubmitToken {
        SubmitToken::__backend_new(generation, 1, device_id)
    }

    /// `host_range` の境界。device に触らない。
    #[test]
    fn host_range_passes_in_range_and_rejects_the_rest() {
        assert_eq!(host_range(0, 16, 16).unwrap(), (0, 16));
        assert_eq!(host_range(8, 8, 16).unwrap(), (8, 8));
        assert_eq!(host_range(16, 0, 16).unwrap(), (16, 0));
        assert_eq!(host_range(0, 0, 16).unwrap(), (0, 0));
        for (offset, len) in [
            (8, 9),
            (0, 17),
            (17, 0),
            (u64::MAX, 1),
            (1, u64::MAX),
            (u64::MAX, u64::MAX),
        ] {
            let r = host_range(offset, len, 16);
            assert!(
                matches!(r, Err(ContractError::InvalidArgument(_))),
                "offset={offset} len={len}: {r:?}"
            );
        }
    }

    #[test]
    fn host_range_rejects_an_overflowing_end_even_for_the_largest_allocation() {
        let r = host_range(u64::MAX, 1, u64::MAX);
        assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
        assert_eq!(host_range(0, 0, 0).unwrap(), (0, 0));
    }

    #[test]
    fn empty_wait_passes_and_non_empty_wait_is_unsupported() {
        assert!(precheck_submit(&[]).is_ok());
        let r = precheck_submit(&[semaphore()]);
        assert!(matches!(r, Err(ContractError::Unsupported { .. })), "{r:?}");
    }

    #[test]
    fn submit_many_rejects_an_empty_list_before_looking_at_wait() {
        let r = precheck_submit_many(0, &[], &[semaphore()], DEVICE_ID, GENERATION);
        assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
    }

    #[test]
    fn submit_many_checks_wait_after_the_list_is_non_empty() {
        let r = precheck_submit_many(1, &[], &[semaphore()], DEVICE_ID, GENERATION);
        assert!(matches!(r, Err(ContractError::Unsupported { .. })), "{r:?}");
    }

    /// 複数の不正が重なるときの順は、`after` の各印、空の列、`wait`（CUDA の同名の検査と同じ）。
    #[test]
    fn submit_many_checks_after_then_empty_then_wait() {
        let foreign = token(GENERATION, DEVICE_ID + 1);
        let stale = token(GENERATION + 1, DEVICE_ID);
        let wait = [semaphore()];
        let r = precheck_submit_many(0, &[foreign], &wait, DEVICE_ID, GENERATION);
        assert_eq!(r, Err(ContractError::DeviceMismatch));
        let r = precheck_submit_many(0, &[stale], &wait, DEVICE_ID, GENERATION);
        assert_eq!(
            r,
            Err(ContractError::DeviceLost {
                generation: GENERATION + 1
            })
        );
        let r = precheck_submit_many(1, &[foreign], &wait, DEVICE_ID, GENERATION);
        assert_eq!(r, Err(ContractError::DeviceMismatch));
    }

    #[test]
    fn after_tokens_are_matched_by_device_then_generation() {
        let own = token(GENERATION, DEVICE_ID);
        assert!(precheck_submit_many(1, &[own], &[], DEVICE_ID, GENERATION).is_ok());

        let foreign = token(GENERATION, DEVICE_ID + 1);
        let r = precheck_submit_many(1, &[own, foreign], &[], DEVICE_ID, GENERATION);
        assert_eq!(r, Err(ContractError::DeviceMismatch));

        let stale = token(GENERATION + 1, DEVICE_ID);
        let r = precheck_submit_many(1, &[stale], &[], DEVICE_ID, GENERATION);
        assert_eq!(
            r,
            Err(ContractError::DeviceLost {
                generation: GENERATION + 1
            })
        );

        // device の識別子が違えば、世代も違う印は `DeviceMismatch` が先に出る。
        let both = token(GENERATION + 1, DEVICE_ID + 1);
        assert_eq!(
            check_token_owner(&both, DEVICE_ID, GENERATION),
            Err(ContractError::DeviceMismatch)
        );
    }

    use BufState::{Done, Failed, Running};

    #[allow(clippy::ptr_arg)] // `Submissions<Vec<_>>` の分類関数は `&Vec` を受ける
    fn classify(group: &Vec<BufState>) -> GroupState {
        group_state_of(group.iter().copied())
    }

    fn table(groups: &[Vec<BufState>]) -> Submissions<Vec<BufState>> {
        let mut subs = Submissions::new();
        for group in groups {
            subs.pending.insert(subs.next_sequence, group.clone());
            subs.next_sequence += 1;
        }
        subs
    }

    #[test]
    fn a_failed_group_is_lost_and_moves_to_the_failed_set() {
        let mut subs = table(&[vec![Done, Failed], vec![Done]]);
        assert_eq!(subs.state_of(1, classify), CompletionState::Lost);
        subs.reclaim(classify);
        assert!(subs.failed.contains(&1));
        assert_eq!(subs.watermark, 2);
        assert_eq!(subs.state_of(1, classify), CompletionState::Lost);
        assert_eq!(subs.state_of(2, classify), CompletionState::Complete);
    }

    #[test]
    fn zero_and_unissued_sequences_are_lost() {
        let mut subs = table(&[vec![Done]]);
        subs.reclaim(classify);
        assert_eq!(subs.state_of(0, classify), CompletionState::Lost);
        assert_eq!(subs.state_of(2, classify), CompletionState::Lost);
        let fresh: Submissions<Vec<BufState>> = Submissions::new();
        assert_eq!(fresh.state_of(0, classify), CompletionState::Lost);
    }

    #[test]
    fn poll_ex_covers_pending_complete_runtime_error_and_unknown_as_distinct_values() {
        let mut subs = table(&[vec![Running], vec![Done], vec![Done, Failed]]);
        subs.reclaim(classify);
        let all = [
            subs.state_ex_of(1, classify),
            subs.state_ex_of(2, classify),
            subs.state_ex_of(3, classify),
            subs.state_ex_of(4, classify),
        ];
        assert_eq!(
            all,
            [
                CompletionStateEx::Pending,
                CompletionStateEx::Complete,
                CompletionStateEx::RuntimeError,
                CompletionStateEx::Unknown,
            ]
        );
    }

    #[test]
    fn poll_ex_of_a_reclaimed_group_is_complete_and_of_a_reclaimed_failure_is_runtime_error() {
        let mut subs = table(&[vec![Done], vec![Failed], vec![Done]]);
        subs.reclaim(classify);
        assert!(subs.pending.is_empty());
        assert_eq!(subs.state_ex_of(1, classify), CompletionStateEx::Complete);
        assert_eq!(
            subs.state_ex_of(2, classify),
            CompletionStateEx::RuntimeError
        );
        assert_eq!(subs.state_ex_of(3, classify), CompletionStateEx::Complete);
    }

    #[test]
    fn poll_ex_of_zero_and_unissued_sequences_is_unknown_never_complete() {
        let mut subs = table(&[vec![Done]]);
        subs.reclaim(classify);
        assert_eq!(subs.state_ex_of(0, classify), CompletionStateEx::Unknown);
        assert_eq!(subs.state_ex_of(2, classify), CompletionStateEx::Unknown);
        assert_eq!(
            subs.state_ex_of(u64::MAX, classify),
            CompletionStateEx::Unknown
        );
        let fresh: Submissions<Vec<BufState>> = Submissions::new();
        assert_eq!(fresh.state_ex_of(1, classify), CompletionStateEx::Unknown);
    }

    #[test]
    fn poll_ex_agrees_with_poll_except_for_the_two_extra_values() {
        let mut subs = table(&[vec![Running], vec![Done], vec![Failed]]);
        subs.reclaim(classify);
        for seq in 0..=4u64 {
            let ex = subs.state_ex_of(seq, classify);
            match subs.state_of(seq, classify) {
                CompletionState::Pending => assert_eq!(ex, CompletionStateEx::Pending),
                CompletionState::Complete => assert_eq!(ex, CompletionStateEx::Complete),
                CompletionState::Lost => assert!(
                    matches!(
                        ex,
                        CompletionStateEx::RuntimeError | CompletionStateEx::Unknown
                    ),
                    "{seq}: {ex:?}"
                ),
            }
        }
    }

    #[test]
    fn an_unfinished_head_blocks_reclaiming_later_groups() {
        let mut subs = table(&[vec![Running], vec![Done]]);
        subs.reclaim(classify);
        assert_eq!(subs.watermark, 0);
        assert_eq!(subs.pending.len(), 2);
        assert_eq!(subs.state_of(1, classify), CompletionState::Pending);
        assert_eq!(subs.state_of(2, classify), CompletionState::Complete);
    }

    #[test]
    fn a_reclaimed_group_that_did_not_fail_is_complete() {
        let mut subs = table(&[vec![Done], vec![Done, Done]]);
        subs.reclaim(classify);
        assert!(subs.pending.is_empty());
        assert!(subs.failed.is_empty());
        assert_eq!(subs.state_of(1, classify), CompletionState::Complete);
        assert_eq!(subs.state_of(2, classify), CompletionState::Complete);
    }

    #[test]
    fn group_state_prefers_failure_over_running() {
        assert_eq!(group_state_of([Running, Failed]), GroupState::Failed);
        assert_eq!(group_state_of([Done, Running]), GroupState::Pending);
        assert_eq!(group_state_of([]), GroupState::Completed);
    }

    #[test]
    fn on_complete_only_ever_sees_a_terminal_state() {
        assert_eq!(
            terminal_state(CompletionState::Complete),
            CompletionState::Complete
        );
        assert_eq!(terminal_state(CompletionState::Lost), CompletionState::Lost);
        assert_eq!(
            terminal_state(CompletionState::Pending),
            CompletionState::Lost
        );
    }

    // ---- on_complete の登録の表（device に触らない）----

    /// 偽の列。0 = 実行中、1 = 完了、2 = 失敗。`wait` で完了にできる。
    type Fake = Arc<AtomicU8>;

    fn fake_state(group: &Fake) -> GroupState {
        match group.load(Ordering::SeqCst) {
            0 => GroupState::Pending,
            2 => GroupState::Failed,
            _ => GroupState::Completed,
        }
    }

    type Seen = Arc<Mutex<Vec<(u64, CompletionState)>>>;

    fn recorder(seen: &Seen, tag: u64) -> Callback {
        let seen = Arc::clone(seen);
        Box::new(move |state| seen.lock().expect("lock").push((tag, state)))
    }

    fn fake_table(states: &[u8]) -> (Submissions<Fake>, Vec<Fake>) {
        let mut subs = Submissions::new();
        let mut groups = Vec::new();
        for state in states {
            let group: Fake = Arc::new(AtomicU8::new(*state));
            subs.pending.insert(subs.next_sequence, Arc::clone(&group));
            subs.next_sequence += 1;
            groups.push(group);
        }
        (subs, groups)
    }

    fn call_all(ready: Vec<(Callback, u64, CompletionState)>) {
        let panic = run_callbacks(ready, || 0, |callback, state| callback(state));
        assert!(panic.is_none());
    }

    #[test]
    fn register_calls_back_at_once_only_for_a_terminal_sequence() {
        let seen: Seen = Arc::default();
        let (mut subs, _groups) = fake_table(&[1, 0]);
        // 回収しないので、完了済みの列は表に残ったままでも `Complete` が決まる。
        let ready = subs.register(1, GEN, GEN, recorder(&seen, 1), fake_state);
        assert!(matches!(ready, Some((_, CompletionState::Complete))));
        assert!(
            subs.register(2, GEN, GEN, recorder(&seen, 2), fake_state)
                .is_none()
        );
        // 払い出していない番号は `Lost` でその場。
        let ready = subs.register(9, GEN, GEN, recorder(&seen, 9), fake_state);
        assert!(matches!(ready, Some((_, CompletionState::Lost))));
        assert_eq!(subs.callbacks.len(), 1);
        assert!(seen.lock().expect("lock").is_empty());
    }

    #[test]
    fn take_terminal_returns_only_finished_registrations_exactly_once() {
        let seen: Seen = Arc::default();
        let (mut subs, groups) = fake_table(&[0, 0, 0]);
        for sequence in 1..=3 {
            assert!(
                subs.register(sequence, GEN, GEN, recorder(&seen, sequence), fake_state)
                    .is_none()
            );
        }
        assert!(subs.take_terminal(GEN, fake_state).is_empty());

        // 先頭が実行中のまま、後ろの 2 つが終わる。回収は止まったままでも後ろの登録は外れる。
        groups[2].store(1, Ordering::SeqCst);
        groups[1].store(2, Ordering::SeqCst);
        call_all(subs.take_terminal(GEN, fake_state));
        assert_eq!(subs.watermark, 0);
        assert_eq!(subs.callbacks.len(), 1);
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![(2, CompletionState::Lost), (3, CompletionState::Complete)]
        );

        // 2 回目の駆動では何も呼ばれず、先頭が終わると 1 回だけ呼ばれる。
        call_all(subs.take_terminal(GEN, fake_state));
        groups[0].store(1, Ordering::SeqCst);
        call_all(subs.take_terminal(GEN, fake_state));
        call_all(subs.take_terminal(GEN, fake_state));
        assert_eq!(seen.lock().expect("lock").len(), 3);
        assert_eq!(
            seen.lock().expect("lock")[2],
            (1, CompletionState::Complete)
        );
        assert!(subs.callbacks.is_empty());
    }

    #[test]
    fn a_registration_for_a_reclaimed_sequence_is_resolved_by_the_watermark() {
        let seen: Seen = Arc::default();
        let (mut subs, groups) = fake_table(&[0]);
        assert!(
            subs.register(1, GEN, GEN, recorder(&seen, 1), fake_state)
                .is_none()
        );
        groups[0].store(1, Ordering::SeqCst);
        subs.reclaim(fake_state);
        assert!(subs.pending.is_empty());
        call_all(subs.take_terminal(GEN, fake_state));
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![(1, CompletionState::Complete)]
        );
    }

    #[test]
    fn take_all_after_waiting_returns_the_actual_state_and_never_pending() {
        let seen: Seen = Arc::default();
        let (mut subs, groups) = fake_table(&[0, 0]);
        for sequence in 1..=2 {
            assert!(
                subs.register(sequence, GEN, GEN, recorder(&seen, sequence), fake_state)
                    .is_none()
            );
        }
        groups[1].store(2, Ordering::SeqCst);
        subs.wait_registered(|group| {
            if group.load(Ordering::SeqCst) == 0 {
                group.store(1, Ordering::SeqCst);
            }
        });
        call_all(subs.take_all(GEN, fake_state));
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![(1, CompletionState::Complete), (2, CompletionState::Lost)]
        );
        assert!(subs.callbacks.is_empty());

        // 待たなかった（実行中のままの）列は `Lost` に寄せる。
        let (mut subs, _groups) = fake_table(&[0]);
        assert!(
            subs.register(1, GEN, GEN, recorder(&seen, 7), fake_state)
                .is_none()
        );
        call_all(subs.take_all(GEN, fake_state));
        assert_eq!(seen.lock().expect("lock")[2], (7, CompletionState::Lost));
    }

    #[test]
    fn a_panicking_callback_does_not_stop_the_rest_and_is_reported_once() {
        let seen: Seen = Arc::default();
        let ready: Vec<(Callback, u64, CompletionState)> = vec![
            (recorder(&seen, 1), 0, CompletionState::Complete),
            (
                Box::new(|_| panic!("callback failed")),
                0,
                CompletionState::Complete,
            ),
            (recorder(&seen, 3), 0, CompletionState::Lost),
        ];
        let payload = run_callbacks(ready, || 0, |callback, state| callback(state));
        assert!(payload.is_some());
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![(1, CompletionState::Complete), (3, CompletionState::Lost)]
        );
    }

    /// 駆動の本体 `drive_table` を通す。callback の中から表の錠を取って登録・駆動しても詰まらない。
    #[test]
    fn callbacks_run_outside_the_lock_so_reentry_does_not_deadlock() {
        type Table = Mutex<Submissions<Fake>>;
        fn drive(table: &Table) {
            drive_table(
                table,
                GEN,
                || GEN,
                fake_state,
                |callback: Callback, state| callback(state),
            );
        }

        let (subs, groups) = fake_table(&[0, 0]);
        let table: Arc<Table> = Arc::new(Mutex::new(subs));
        let seen: Seen = Arc::default();
        let inner_seen = Arc::clone(&seen);
        let inner_table = Arc::clone(&table);
        let second_group = Arc::clone(&groups[1]);
        let outer: Callback = Box::new(move |state| {
            inner_seen.lock().expect("lock").push((1, state));
            // 錠が空いている。
            assert!(inner_table.try_lock().is_ok());
            // 再入: 登録と駆動を、この callback の中から行う。
            register_table(
                &inner_table,
                2,
                GEN,
                || GEN,
                recorder(&inner_seen, 22),
                fake_state,
                |callback: Callback, state| callback(state),
            );
            second_group.store(1, Ordering::SeqCst);
            drive(&inner_table);
        });
        lock_table(&table).callbacks.push((1, GEN, outer));
        drive(&table);
        assert!(seen.lock().expect("lock").is_empty());

        groups[0].store(1, Ordering::SeqCst);
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker_table = Arc::clone(&table);
        std::thread::spawn(move || {
            drive(&worker_table);
            done_tx.send(()).expect("send");
        });
        done_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("re-entering from a callback must not deadlock");
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![
                (1, CompletionState::Complete),
                (22, CompletionState::Complete)
            ]
        );
        drive(&table);
        assert_eq!(seen.lock().expect("lock").len(), 2);
    }

    #[test]
    fn drive_table_runs_the_rest_then_propagates_the_first_panic() {
        let seen: Seen = Arc::default();
        let (subs, _groups) = fake_table(&[1, 1, 1]);
        let table = Mutex::new(subs);
        {
            let mut subs = lock_table(&table);
            subs.callbacks.push((1, GEN, recorder(&seen, 1)));
            subs.callbacks
                .push((2, GEN, Box::new(|_| panic!("callback failed"))));
            subs.callbacks.push((3, GEN, recorder(&seen, 3)));
        }
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drive_table(
                &table,
                GEN,
                || GEN,
                fake_state,
                |callback: Callback, state| callback(state),
            );
        }));
        assert!(outcome.is_err());
        assert_eq!(seen.lock().expect("lock").len(), 2);
        // 登録は残らず、次の駆動で二重に呼ばれない。
        drive_table(
            &table,
            GEN,
            || GEN,
            fake_state,
            |callback: Callback, state| callback(state),
        );
        assert_eq!(seen.lock().expect("lock").len(), 2);
        assert!(lock_table(&table).callbacks.is_empty());
    }

    /// 3 つの終端の登録を積んだ表。callback の本体は `make` が作る（番号は 1 から）。
    fn table_with_three(make: impl Fn(u64) -> Callback) -> Mutex<Submissions<Fake>> {
        let (mut subs, _groups) = fake_table(&[1, 1, 1]);
        for sequence in 1..=3 {
            subs.callbacks.push((sequence, GEN, make(sequence)));
        }
        Mutex::new(subs)
    }

    #[test]
    fn drive_table_with_calls_the_hook_once_after_classifying_and_before_the_callbacks() {
        let seen: Seen = Arc::default();
        let table = table_with_three(|sequence| recorder(&seen, sequence));
        // 順の記録: 100 = 分類、0 = hook、1〜3 = callback。
        let classifying = &seen;
        let classify = |group: &Fake| {
            classifying
                .lock()
                .expect("lock")
                .push((100, CompletionState::Pending));
            fake_state(group)
        };
        let hooked = &seen;
        drive_table_with(
            &table,
            GEN,
            || GEN,
            classify,
            || {
                hooked
                    .lock()
                    .expect("lock")
                    .push((0, CompletionState::Pending))
            },
            |callback: Callback, state| callback(state),
        );
        let order: Vec<u64> = seen
            .lock()
            .expect("lock")
            .iter()
            .map(|(tag, _)| *tag)
            .collect();
        let hook_at = order.iter().position(|tag| *tag == 0).expect("hook ran");
        assert_eq!(order.iter().filter(|tag| **tag == 0).count(), 1);
        assert!(order[..hook_at].iter().all(|tag| *tag == 100));
        assert!(!order[..hook_at].is_empty());
        assert_eq!(order[hook_at + 1..].to_vec(), vec![1, 2, 3]);
    }

    #[test]
    fn drive_table_with_runs_every_callback_when_the_hook_panics_and_propagates_the_hook_panic() {
        let call = |callback: Callback, state| callback(state);
        let seen: Seen = Arc::default();
        let table = table_with_three(|sequence| recorder(&seen, sequence));
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drive_table_with(
                &table,
                GEN,
                || GEN,
                fake_state,
                || panic!("hook failed"),
                call,
            );
        }));
        let payload = outcome.expect_err("the hook panic is propagated");
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"hook failed"));
        assert_eq!(seen.lock().expect("lock").len(), 3);
        assert!(lock_table(&table).callbacks.is_empty());

        // callback も panic したときは、hook の中身が伝わり、残りの callback は呼ばれる。
        let seen: Seen = Arc::default();
        let table = table_with_three(|sequence| {
            if sequence == 2 {
                Box::new(|_| panic!("callback failed"))
            } else {
                recorder(&seen, sequence)
            }
        });
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drive_table_with(
                &table,
                GEN,
                || GEN,
                fake_state,
                || panic!("hook failed"),
                call,
            );
        }));
        let payload = outcome.expect_err("the hook panic is propagated");
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"hook failed"));
        assert_eq!(seen.lock().expect("lock").len(), 2);
    }

    #[test]
    fn drive_table_with_gives_lost_to_taken_callbacks_when_the_hook_advances_the_generation() {
        let call = |callback: Callback, state| callback(state);
        // 世代が進まなければ、決めた状態のまま。
        let seen: Seen = Arc::default();
        let table = table_with_three(|sequence| recorder(&seen, sequence));
        let generation = AtomicU64::new(GEN);
        drive_table_with(
            &table,
            GEN,
            || generation.load(Ordering::SeqCst),
            fake_state,
            || {},
            call,
        );
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![
                (1, CompletionState::Complete),
                (2, CompletionState::Complete),
                (3, CompletionState::Complete)
            ]
        );

        // hook が世代を進めると、取り出した callback は `Lost` を受ける。
        let seen: Seen = Arc::default();
        let table = table_with_three(|sequence| recorder(&seen, sequence));
        let generation = AtomicU64::new(GEN);
        drive_table_with(
            &table,
            GEN,
            || generation.load(Ordering::SeqCst),
            fake_state,
            || generation.store(GEN + 1, Ordering::SeqCst),
            call,
        );
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![
                (1, CompletionState::Lost),
                (2, CompletionState::Lost),
                (3, CompletionState::Lost)
            ]
        );
    }

    #[test]
    fn register_table_propagates_the_panic_of_an_at_once_callback_and_keeps_the_lock_usable() {
        let seen: Seen = Arc::default();
        // 番号 1 は完了済み（登録の時点で終端）、番号 2 は実行中。
        let (subs, groups) = fake_table(&[1, 0]);
        let table = Mutex::new(subs);
        let call = |callback: Callback, state| callback(state);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            register_table(
                &table,
                1,
                GEN,
                || GEN,
                Box::new(|_| panic!("callback failed")),
                fake_state,
                call,
            );
        }));
        // その場で呼んだ callback の panic は、登録の呼び出しから伝わる。
        assert!(outcome.is_err());
        // 錠は毒化せず放されていて、登録は残らない。
        assert!(table.try_lock().is_ok());
        assert!(lock_table(&table).callbacks.is_empty());
        // そのあとも、登録と駆動が使える。
        register_table(&table, 2, GEN, || GEN, recorder(&seen, 2), fake_state, call);
        assert!(seen.lock().expect("lock").is_empty());
        groups[1].store(1, Ordering::SeqCst);
        drive_table(&table, GEN, || GEN, fake_state, call);
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![(2, CompletionState::Complete)]
        );
    }

    #[test]
    fn finish_table_waits_calls_the_rest_and_swallows_panics() {
        let seen: Seen = Arc::default();
        let (mut subs, groups) = fake_table(&[0, 0]);
        subs.callbacks
            .push((1, GEN, Box::new(|_| panic!("callback failed"))));
        subs.callbacks.push((2, GEN, recorder(&seen, 2)));
        finish_table(
            &mut subs,
            GEN,
            |group| group.store(1, Ordering::SeqCst),
            fake_state,
            |callback: Callback, state| callback(state),
        );
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![(2, CompletionState::Complete)]
        );
        assert!(subs.callbacks.is_empty());
        assert_eq!(groups[0].load(Ordering::SeqCst), 1);
    }

    /// `Drop` が panic する panic の中身（`panic_any` に渡す）。
    struct PanicOnDrop;
    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            panic!("payload drop failed");
        }
    }

    fn drop_bomb() -> Callback {
        Box::new(|_| std::panic::panic_any(PanicOnDrop))
    }

    #[test]
    fn drive_table_calls_the_rest_when_a_discarded_payload_panics_on_drop() {
        let seen: Seen = Arc::default();
        let (subs, _groups) = fake_table(&[1, 1, 1, 1]);
        let table = Mutex::new(subs);
        {
            let mut subs = lock_table(&table);
            subs.callbacks.push((1, GEN, drop_bomb()));
            subs.callbacks.push((2, GEN, drop_bomb()));
            subs.callbacks.push((3, GEN, recorder(&seen, 3)));
            subs.callbacks.push((4, GEN, recorder(&seen, 4)));
        }
        let call = |callback: Callback, state| callback(state);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drive_table(&table, GEN, || GEN, fake_state, call);
        }));
        // 最初の中身だけが伝わり、2 個目の中身の破棄の panic は止まる。後ろの callback も 1 回ずつ呼ばれる。
        let payload = outcome.expect_err("the first payload is propagated");
        assert!(payload.is::<PanicOnDrop>());
        std::mem::forget(payload);
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![
                (3, CompletionState::Complete),
                (4, CompletionState::Complete)
            ]
        );
        assert!(lock_table(&table).callbacks.is_empty());
    }

    #[test]
    fn finish_table_does_not_unwind_when_a_discarded_payload_panics_on_drop() {
        let seen: Seen = Arc::default();
        let (mut subs, _groups) = fake_table(&[0, 0, 0]);
        subs.callbacks.push((1, GEN, drop_bomb()));
        subs.callbacks.push((2, GEN, drop_bomb()));
        subs.callbacks.push((3, GEN, recorder(&seen, 3)));
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            finish_table(
                &mut subs,
                GEN,
                |group| group.store(1, Ordering::SeqCst),
                fake_state,
                |callback: Callback, state| callback(state),
            );
        }));
        assert!(outcome.is_ok());
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![(3, CompletionState::Complete)]
        );
        assert!(subs.callbacks.is_empty());
    }

    #[test]
    fn a_panicking_classify_does_not_lose_registrations() {
        let seen: Seen = Arc::default();
        let (mut subs, _groups) = fake_table(&[0]);
        assert!(
            subs.register(1, GEN, GEN, recorder(&seen, 1), fake_state)
                .is_none()
        );
        let boom = |_: &Fake| -> GroupState { panic!("classify failed") };
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            subs.take_terminal(GEN, boom)
        }));
        assert!(outcome.is_err());
        assert_eq!(subs.callbacks.len(), 1);
    }

    #[test]
    fn wait_result_does_not_report_a_failure_as_device_lost() {
        assert!(wait_result(CompletionState::Complete).is_ok());
        let lost = wait_result(CompletionState::Lost);
        assert!(
            matches!(lost, Err(ContractError::BackendFailure { .. })),
            "{lost:?}"
        );
        let pending = wait_result(CompletionState::Pending);
        assert!(
            matches!(pending, Err(ContractError::BackendFailure { .. })),
            "{pending:?}"
        );
    }

    #[test]
    fn unissued_numbers_are_zero_and_numbers_from_the_next_sequence() {
        let fresh: Submissions<Vec<BufState>> = Submissions::new();
        for sequence in [0, 1, u64::MAX] {
            assert_eq!(fresh.unissued_last(sequence), Some(0), "{sequence}");
        }
        let mut subs: Submissions<Vec<BufState>> = Submissions::new();
        subs.next_sequence = 4;
        for sequence in [0, 4, 5, u64::MAX] {
            assert_eq!(subs.unissued_last(sequence), Some(3), "{sequence}");
        }
        for sequence in [1, 2, 3] {
            assert_eq!(subs.unissued_last(sequence), None, "{sequence}");
        }
        assert_eq!(subs.next_sequence, 4);
        assert!(subs.pending.is_empty());
    }

    #[test]
    fn the_unissued_wait_error_names_the_requested_and_last_numbers() {
        assert_eq!(
            unissued_wait_error(9, 3),
            ContractError::InvalidArgument(
                "wait_blocking: sequence 9 was not returned by submit on this device (last returned: 3)"
                    .into()
            )
        );
    }

    fn available(start_seconds: f64, end_seconds: f64) -> GpuTiming {
        GpuTiming::Available {
            start_seconds,
            end_seconds,
        }
    }

    #[test]
    fn gpu_timing_covers_the_four_returns() {
        let mut subs = table(&[vec![Done], vec![Running], vec![Failed], vec![Done]]);
        subs.record_timing(1, 1.0, 2.5);
        assert_eq!(subs.timing_of(1, classify), available(1.0, 2.5));
        assert_eq!(subs.timing_of(2, classify), GpuTiming::Pending);
        assert_eq!(subs.timing_of(3, classify), GpuTiming::Unavailable);
        // 完了していて時刻を残していない投入。
        assert_eq!(subs.timing_of(4, classify), GpuTiming::Reclaimed);
    }

    #[test]
    fn gpu_timing_boundaries_follow_the_watermark_and_the_failed_set() {
        let mut subs = table(&[vec![Done], vec![Failed], vec![Done], vec![Running]]);
        subs.reclaim(classify);
        assert_eq!(subs.watermark, 3);
        assert_eq!(subs.timing_of(0, classify), GpuTiming::Unavailable);
        assert_eq!(subs.timing_of(1, classify), GpuTiming::Reclaimed);
        assert_eq!(subs.timing_of(2, classify), GpuTiming::Unavailable);
        assert_eq!(subs.timing_of(3, classify), GpuTiming::Reclaimed);
        assert_eq!(subs.timing_of(4, classify), GpuTiming::Pending);
        assert_eq!(subs.timing_of(5, classify), GpuTiming::Unavailable);
        assert_eq!(subs.timing_of(u64::MAX, classify), GpuTiming::Unavailable);
    }

    #[test]
    fn gpu_timing_keeps_a_recorded_time_after_reclaiming() {
        let mut subs = table(&[vec![Done]]);
        subs.record_timing(1, 3.0, 4.0);
        subs.reclaim(classify);
        assert_eq!(subs.timing_of(1, classify), available(3.0, 4.0));
    }

    #[test]
    fn the_timing_table_drops_the_smallest_sequence_past_1024_entries() {
        let mut subs: Submissions<Vec<BufState>> = Submissions::new();
        for sequence in 1..=1025u64 {
            subs.pending.insert(sequence, vec![Done]);
            subs.next_sequence = sequence + 1;
            subs.record_timing(sequence, sequence as f64, sequence as f64 + 0.5);
            subs.reclaim(classify);
        }
        assert_eq!(subs.timings.len(), 1024);
        assert_eq!(subs.timing_of(1, classify), GpuTiming::Reclaimed);
        assert_eq!(subs.timing_of(2, classify), available(2.0, 2.5));
        assert_eq!(subs.timing_of(1025, classify), available(1025.0, 1025.5));
    }

    #[test]
    fn gpu_timing_does_not_reclaim_or_change_the_table() {
        let subs = table(&[vec![Done], vec![Done]]);
        for sequence in 0..4 {
            let _ = subs.timing_of(sequence, classify);
        }
        assert_eq!(subs.watermark, 0);
        assert_eq!(subs.pending.len(), 2);
        assert!(subs.failed.is_empty());
        assert!(subs.timings.is_empty());
    }

    #[test]
    fn span_takes_the_earliest_start_and_the_latest_end() {
        assert_eq!(
            span_of([(2.0, 3.0), (1.0, 2.5), (2.5, 4.0)]),
            Some((1.0, 4.0))
        );
        assert_eq!(span_of([(1.0, 1.0)]), Some((1.0, 1.0)));
    }

    #[test]
    fn span_rejects_empty_non_finite_and_reversed_times() {
        assert_eq!(span_of([]), None);
        assert_eq!(span_of([(1.0, f64::NAN)]), None);
        assert_eq!(span_of([(f64::INFINITY, f64::INFINITY)]), None);
        assert_eq!(span_of([(1.0, 2.0), (3.0, 2.0)]), None);
    }

    #[test]
    fn span_rejects_zero_times_even_when_other_pairs_are_valid() {
        assert_eq!(span_of([(0.0, 0.0)]), None);
        assert_eq!(span_of([(0.0, 1.0)]), None);
        assert_eq!(span_of([(1.0, 0.0)]), None);
        assert_eq!(span_of([(1.0, 2.0), (0.0, 0.0)]), None);
        assert_eq!(span_of([(-1.0, 2.0)]), None);
    }

    #[test]
    fn complete_wait_records_only_for_the_unbounded_wait_with_a_valid_span() {
        let mut subs = table(&[]);
        assert!(!subs.complete_wait(1, Some((1.0, 2.0)), false));
        assert!(subs.timings.is_empty());
        assert!(!subs.complete_wait(2, None, true));
        assert!(subs.timings.is_empty());
        assert!(subs.complete_wait(3, Some((1.0, 2.0)), true));
        assert_eq!(subs.timing_of(3, classify), available(1.0, 2.0));
        assert_eq!(subs.timings.len(), 1);
    }

    #[test]
    fn reclaiming_never_writes_the_timing_table() {
        let mut subs = table(&[vec![Done], vec![Done]]);
        subs.reclaim(classify);
        assert!(subs.timings.is_empty());
        assert_eq!(subs.timing_of(1, classify), GpuTiming::Reclaimed);
    }

    /// 呼ぶたびに状態が進む分類。1 回目は `Pending`、2 回目以降は `Completed`（回収と答えの間の完了を模す）。
    fn completes_after_first_look(
        calls: &std::cell::Cell<u32>,
    ) -> impl Fn(&Vec<BufState>) -> GroupState + Copy + '_ {
        move |_| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                GroupState::Pending
            } else {
                GroupState::Completed
            }
        }
    }

    #[test]
    fn poll_state_of_a_stalled_head_is_pending_and_never_complete_while_in_the_table() {
        let mut subs = table(&[vec![Done]]);
        let state =
            subs.reclaim_and_state_of(1, completes_after_first_look(&std::cell::Cell::new(0)));
        assert_eq!(state, CompletionState::Pending);
        assert!(subs.pending.contains_key(&1));
        // 次の呼び出しで完了と分かれば、答えと同時に表から外れる。
        assert_eq!(
            subs.reclaim_and_state_of(1, classify),
            CompletionState::Complete
        );
        assert!(!subs.pending.contains_key(&1));
        assert_eq!(subs.timing_of(1, classify), GpuTiming::Reclaimed);
    }

    #[test]
    fn poll_ex_state_of_a_stalled_head_is_pending_and_never_complete_while_in_the_table() {
        let mut subs = table(&[vec![Done]]);
        let state =
            subs.reclaim_and_state_ex_of(1, completes_after_first_look(&std::cell::Cell::new(0)));
        assert_eq!(state, CompletionStateEx::Pending);
        assert!(subs.pending.contains_key(&1));
        assert_eq!(
            subs.reclaim_and_state_ex_of(1, classify),
            CompletionStateEx::Complete
        );
        assert!(!subs.pending.contains_key(&1));
    }

    #[test]
    fn a_non_pending_answer_for_a_head_always_comes_with_removal_from_the_table() {
        // 1 回目の分類が Pending なら Pending、そうでなければ表から外れている。
        for first in [
            GroupState::Pending,
            GroupState::Completed,
            GroupState::Failed,
        ] {
            let mut subs = table(&[vec![Done]]);
            let calls = std::cell::Cell::new(0_u32);
            let classify_fn = |_: &Vec<BufState>| {
                calls.set(calls.get() + 1);
                if calls.get() == 1 {
                    first
                } else {
                    GroupState::Completed
                }
            };
            let state = subs.reclaim_and_state_of(1, classify_fn);
            assert_eq!(
                state != CompletionState::Pending,
                !subs.pending.contains_key(&1),
                "{first:?} {state:?}"
            );
        }
    }

    #[test]
    fn a_complete_answer_behind_an_unfinished_head_stays_in_the_table() {
        // 先頭が未完了なら、後ろの完了済みの列は `Complete` と答えても表に残る（既存の設計）。
        let mut subs = table(&[vec![Running], vec![Done]]);
        assert_eq!(
            subs.reclaim_and_state_of(2, classify),
            CompletionState::Complete
        );
        assert!(subs.pending.contains_key(&2));
    }

    #[test]
    fn take_terminal_keeps_a_head_that_completes_between_reclaiming_and_delivery() {
        let mut subs = table(&[vec![Done]]);
        subs.callbacks.push((1, 1, Box::new(|_| {})));
        let calls = std::cell::Cell::new(0);
        let ready = subs.take_terminal(1, completes_after_first_look(&calls));
        assert!(ready.is_empty());
        assert_eq!(subs.callbacks.len(), 1);
        assert!(subs.pending.contains_key(&1));
    }

    #[test]
    fn claim_rejects_id_zero_unknown_ids_and_duplicates_without_changing_the_set() {
        let open = OpenEncoders::new();
        open.lock().extend([(5, Vec::new()), (6, Vec::new())]);
        for ids in [&[0_u64][..], &[5, 7][..], &[5, 5][..]] {
            let r = open.claim(ids);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            assert_eq!(open.lock().len(), 2);
        }
        assert!(open.claim(&[5, 6]).is_ok());
        assert!(open.lock().is_empty());
    }

    /// 記録 1 件（パイプラインの識別子だけを変える基準の値）。
    fn record_of(pipeline: u64) -> DispatchRecord {
        DispatchRecord {
            pipeline,
            bindings: Vec::new(),
            constants: Vec::new(),
            dispatch_dims: [1, 1, 1],
            threads_per_threadgroup: [1, 1, 1],
            threadgroup_memory: Vec::new(),
        }
    }

    #[test]
    fn record_appends_to_an_open_encoder_in_order() {
        let open = OpenEncoders::new();
        open.lock().insert(5, Vec::new());
        assert!(open.record(5, record_of(1)).is_ok());
        assert!(open.record(5, record_of(2)).is_ok());
        let claimed = open.claim(&[5]).expect("claim");
        assert_eq!(claimed, vec![vec![record_of(1), record_of(2)]]);
    }

    #[test]
    fn record_rejects_an_unopened_id_without_creating_it() {
        let open = OpenEncoders::new();
        open.lock().insert(5, Vec::new());
        for id in [0_u64, 6] {
            let r = open.record(id, record_of(1));
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
        }
        assert_eq!(open.lock().len(), 1);
        assert!(open.lock().get(&5).is_some_and(Vec::is_empty));
    }

    #[test]
    fn claim_returns_the_records_in_the_given_order_and_removes_them() {
        let open = OpenEncoders::new();
        open.lock().extend([
            (5, vec![record_of(1).into()]),
            (6, Vec::new()),
            (7, vec![record_of(3).into()]),
        ]);
        let claimed = open.claim(&[7, 5, 6]).expect("claim");
        assert_eq!(
            claimed,
            vec![vec![record_of(3)], vec![record_of(1)], Vec::new()]
        );
        assert!(open.lock().is_empty());
    }

    #[test]
    fn is_open_reports_membership_without_changing_the_set() {
        let open = OpenEncoders::new();
        open.lock().insert(5, Vec::new());
        assert!(!open.is_open(0));
        assert!(!open.is_open(6));
        assert!(open.is_open(5));
        assert!(open.is_open(5));
        assert_eq!(open.lock().len(), 1);
    }

    /// 全項目を受理する基準の入力（スロット 0 が束縛、1 が定数）。
    struct DispatchFixture {
        bindings: Vec<BindingArg>,
        constants: Vec<ConstantArg>,
        threadgroup: Vec<ThreadgroupArg>,
        layout: Vec<u32>,
        dims: [u32; 3],
        threads: [u32; 3],
        max_dims: [u32; 3],
        device_axes: [u64; 3],
        pipeline_total: u64,
        pipeline_static: u64,
        device_memory: u64,
    }

    impl DispatchFixture {
        fn new() -> Self {
            Self {
                bindings: vec![BindingArg {
                    slot: 0,
                    offset: 16,
                    buffer_len: 64,
                }],
                constants: vec![ConstantArg { slot: 1, len: 8 }],
                threadgroup: vec![ThreadgroupArg {
                    index: 0,
                    bytes: 32,
                }],
                layout: vec![0, 1],
                dims: [4, 2, 1],
                threads: [8, 4, 1],
                max_dims: [u32::MAX; 3],
                device_axes: [1024, 1024, 64],
                pipeline_total: 1024,
                pipeline_static: 0,
                device_memory: 32768,
            }
        }

        fn check(&self) -> Result<(), ContractError> {
            check_dispatch_args(&DispatchArgs {
                dispatch_dims: self.dims,
                threads_per_threadgroup: self.threads,
                bindings: &self.bindings,
                constants: &self.constants,
                threadgroup_memory: &self.threadgroup,
                layout_slots: &self.layout,
                pipeline_max_total_threads: self.pipeline_total,
                pipeline_static_threadgroup_memory: self.pipeline_static,
                device_max_threadgroup_memory: self.device_memory,
                device_max_threads_per_threadgroup: self.device_axes,
                max_dispatch_dims: self.max_dims,
            })
        }
    }

    /// 拒否が `InvalidArgument` で、文言に `needle` を含むこと。
    fn assert_invalid(r: Result<(), ContractError>, needle: &str) {
        match r {
            Err(ContractError::InvalidArgument(m)) => {
                assert!(m.contains(needle), "{m} should contain {needle}")
            }
            other => panic!("expected InvalidArgument({needle}), got {other:?}"),
        }
    }

    #[test]
    fn dispatch_args_baseline_is_accepted() {
        assert!(DispatchFixture::new().check().is_ok());
    }

    #[test]
    fn dispatch_dims_zero_and_over_limit_are_rejected() {
        let mut f = DispatchFixture::new();
        f.dims = [1, 0, 1];
        assert_invalid(f.check(), "dispatch_dims");
        let mut f = DispatchFixture::new();
        f.max_dims = [4, 2, 1];
        assert!(f.check().is_ok());
        f.dims = [4, 3, 1];
        assert_invalid(f.check(), "dispatch_dims");
    }

    #[test]
    fn threads_zero_axis_limit_and_product_overflow_are_rejected() {
        let mut f = DispatchFixture::new();
        f.threads = [0, 1, 1];
        assert_invalid(f.check(), "threads_per_threadgroup");
        let mut f = DispatchFixture::new();
        f.threads = [1025, 1, 1];
        assert_invalid(f.check(), "threads_per_threadgroup");
        let mut f = DispatchFixture::new();
        f.threads = [32, 32, 1];
        assert!(f.check().is_ok());
        f.pipeline_total = 1023;
        assert_invalid(f.check(), "threads_per_threadgroup");
        let mut f = DispatchFixture::new();
        f.device_axes = [u64::MAX; 3];
        f.threads = [u32::MAX; 3];
        f.pipeline_total = u64::MAX;
        assert_invalid(f.check(), "threads_per_threadgroup");
    }

    #[test]
    fn slot_limit_duplicates_and_layout_mismatch_are_rejected() {
        let mut f = DispatchFixture::new();
        f.bindings[0].slot = 30;
        f.layout = vec![30, 1];
        assert!(f.check().is_ok());
        f.bindings[0].slot = 31;
        f.layout = vec![31, 1];
        assert_invalid(f.check(), "31");

        let mut f = DispatchFixture::new();
        f.constants[0].slot = 0;
        f.layout = vec![0];
        assert_invalid(f.check(), "0");

        let mut f = DispatchFixture::new();
        f.layout = vec![0];
        assert_invalid(f.check(), "1");

        let mut f = DispatchFixture::new();
        f.layout = vec![0, 1, 7];
        assert_invalid(f.check(), "7");
    }

    #[test]
    fn binding_offset_accepts_the_length_and_rejects_one_more() {
        let mut f = DispatchFixture::new();
        f.bindings[0].offset = 64;
        assert!(f.check().is_ok());
        f.bindings[0].offset = 68;
        assert_invalid(f.check(), "exceeds the buffer length");
    }

    #[test]
    fn binding_offset_not_multiple_of_four_is_rejected() {
        let mut f = DispatchFixture::new();
        for offset in [1, 2, 3, 62] {
            f.bindings[0].offset = offset;
            assert_invalid(f.check(), "not a multiple of 4");
        }
        f.bindings[0].offset = 60;
        assert!(f.check().is_ok());
    }

    #[test]
    fn constant_length_bounds_and_empty_are_rejected() {
        let mut f = DispatchFixture::new();
        f.constants[0].len = 4096;
        assert!(f.check().is_ok());
        f.constants[0].len = 4097;
        assert_invalid(f.check(), "slot 1");
        f.constants[0].len = 0;
        assert_invalid(f.check(), "slot 1");
    }

    #[test]
    fn threadgroup_memory_index_alignment_duplicates_and_total_are_checked() {
        let mut f = DispatchFixture::new();
        f.threadgroup[0].index = 30;
        assert!(f.check().is_ok());
        f.threadgroup[0].index = 31;
        assert_invalid(f.check(), "31");

        let mut f = DispatchFixture::new();
        f.threadgroup[0].bytes = 24;
        assert_invalid(f.check(), "index 0");

        let mut f = DispatchFixture::new();
        f.threadgroup.push(ThreadgroupArg {
            index: 0,
            bytes: 16,
        });
        assert_invalid(f.check(), "index: 0");

        let mut f = DispatchFixture::new();
        f.pipeline_static = 100;
        f.device_memory = 132;
        assert!(f.check().is_ok());
        f.device_memory = 131;
        assert_invalid(f.check(), "threadgroup memory");
        f.threadgroup[0].bytes = 48;
        f.device_memory = 148;
        assert!(f.check().is_ok());
        f.threadgroup[0].bytes = 64;
        assert_invalid(f.check(), "threadgroup memory");
    }

    #[test]
    fn closing_removes_the_id_and_is_harmless_twice() {
        let open = OpenEncoders::new();
        open.lock().insert(9, vec![record_of(1).into()]);
        open.close(9);
        open.close(9);
        assert!(open.lock().is_empty());
    }

    /// 束縛 1 件だけを持つ記録（slot・識別子・世代を指定する）。
    fn bound(slot: u32, buffer_id: u64, generation: u64) -> DispatchRecord {
        DispatchRecord {
            bindings: vec![RecordedBinding {
                slot,
                buffer_id,
                generation,
                offset: 0,
            }],
            ..record_of(1)
        }
    }

    /// 識別子 1 に世代 3 のバッファだけがある表の引き方。
    fn table_with_buffer_one(id: u64) -> Option<u64> {
        (id == 1).then_some(3)
    }

    #[test]
    fn recorded_buffers_that_are_all_alive_are_accepted() {
        let records = vec![vec![bound(0, 1, 3)], vec![bound(1, 1, 3), record_of(2)]];
        assert!(check_recorded_buffers(&records, table_with_buffer_one, 3).is_ok());
        assert!(check_recorded_buffers(&[], table_with_buffer_one, 3).is_ok());
    }

    #[test]
    fn a_missing_stale_or_old_generation_buffer_is_rejected_with_its_slot() {
        let cases = [
            ("missing", bound(4, 2, 3), 3),
            ("entry generation", bound(5, 1, 2), 2),
            ("device generation", bound(6, 1, 3), 4),
        ];
        for (name, record, current) in cases {
            let slot = record.bindings[0].slot;
            let r = check_recorded_buffers(&[vec![record]], table_with_buffer_one, current);
            match r {
                Err(ContractError::InvalidArgument(msg)) => {
                    assert!(msg.contains(&format!("slot {slot}")), "{name}: {msg}");
                }
                other => panic!("{name}: {other:?}"),
            }
        }
    }

    #[test]
    fn a_failure_in_a_later_group_rejects_the_whole_set() {
        let records = vec![vec![bound(0, 1, 3)], vec![bound(7, 9, 3)]];
        let r = check_recorded_buffers(&records, table_with_buffer_one, 3);
        match r {
            Err(ContractError::InvalidArgument(msg)) => assert!(msg.contains("slot 7"), "{msg}"),
            other => panic!("{other:?}"),
        }
    }

    /// 計画の試験の入力（パイプラインの識別子と共有メモリの index）。
    #[derive(Debug, PartialEq)]
    struct Step(u64, Vec<u32>);

    fn plan(groups: Vec<Vec<Step>>) -> Vec<Vec<(Step, bool)>> {
        encode_plan(groups, |s| s.0, |s| s.1.as_slice())
    }

    fn summary(runs: &[Vec<(Step, bool)>]) -> Vec<Vec<(u64, bool)>> {
        runs.iter()
            .map(|run| run.iter().map(|(s, set)| (s.0, *set)).collect())
            .collect()
    }

    #[test]
    fn empty_groups_make_no_run_and_groups_do_not_share_a_run() {
        assert!(plan(vec![]).is_empty());
        assert!(plan(vec![vec![], vec![]]).is_empty());
        let runs = plan(vec![
            vec![Step(1, vec![])],
            vec![],
            vec![Step(1, vec![]), Step(1, vec![])],
        ]);
        assert_eq!(
            summary(&runs),
            vec![vec![(1, true)], vec![(1, true), (1, false)]]
        );
    }

    #[test]
    fn the_pipeline_is_set_again_only_when_it_changes() {
        let runs = plan(vec![vec![
            Step(1, vec![]),
            Step(1, vec![]),
            Step(2, vec![]),
            Step(1, vec![]),
        ]]);
        assert_eq!(
            summary(&runs),
            vec![vec![(1, true), (1, false), (2, true), (1, true)]]
        );
    }

    #[test]
    fn a_missing_threadgroup_index_ends_the_run_and_sets_the_pipeline_again() {
        let runs = plan(vec![vec![
            Step(1, vec![0]),
            Step(1, vec![0, 1]),
            Step(1, vec![0]),
            Step(1, vec![]),
        ]]);
        assert_eq!(
            summary(&runs),
            vec![
                vec![(1, true), (1, false)],
                vec![(1, true)],
                vec![(1, true)]
            ]
        );
    }

    #[test]
    fn every_record_comes_out_once_in_order() {
        let groups = vec![
            vec![Step(1, vec![2]), Step(2, vec![2]), Step(2, vec![])],
            vec![Step(3, vec![])],
        ];
        let flat: Vec<u64> = plan(groups)
            .into_iter()
            .flatten()
            .map(|(s, _)| s.0)
            .collect();
        assert_eq!(flat, vec![1, 2, 2, 3]);
    }

    #[test]
    fn pool_returns_the_same_slot_only_for_the_same_length() {
        let mut pool: SizePool<&str> = SizePool::new();
        assert!(pool.put(16, 7, "a").is_none());
        assert!(pool.take(32).is_none());
        assert_eq!(pool.entries, 1);
        assert_eq!(pool.take(16), Some((7, "a")));
        assert_eq!(pool.entries, 0);
        assert_eq!(pool.bytes, 0);
        assert!(pool.take(16).is_none());
    }

    #[test]
    fn pool_counts_reuses_and_slot_matches() {
        let mut pool: SizePool<u8> = SizePool::new();
        assert!(pool.take(16).is_none());
        assert_eq!(pool.reuse_count, 0);
        for round in 0..10_u8 {
            assert!(pool.put(16, 3, round).is_none());
            assert_eq!(pool.take(16), Some((3, round)));
        }
        assert_eq!(pool.reuse_count, 10);
        assert_eq!(pool.slot_match_count, 10);
        // 別の slot を入れた後に古い slot を取り出しても、一致には数えない。
        assert!(pool.put(16, 4, 0).is_none());
        assert!(pool.put(16, 5, 1).is_none());
        assert_eq!(pool.take(16), Some((5, 1)));
        assert_eq!(pool.take(16), Some((4, 0)));
        assert_eq!(pool.reuse_count, 12);
        assert_eq!(pool.slot_match_count, 11);
    }

    #[test]
    fn pool_rejects_past_the_entry_limit_and_keeps_its_contents() {
        let mut pool: SizePool<usize> = SizePool::new();
        for i in 0..POOL_MAX_ENTRIES {
            assert!(pool.put(8, i as u64, i).is_none());
        }
        assert_eq!(pool.put(8, 99, 99), Some(99));
        assert_eq!(pool.entries, POOL_MAX_ENTRIES);
        assert_eq!(pool.bytes, 8 * POOL_MAX_ENTRIES as u64);
        // 取り出すと空きができる。
        assert!(pool.take(8).is_some());
        assert!(pool.put(8, 99, 99).is_none());
    }

    #[test]
    fn pool_rejects_past_the_byte_limit_and_overflow() {
        let mut pool: SizePool<u8> = SizePool::new();
        assert!(pool.put(POOL_MAX_BYTES, 1, 0).is_none());
        assert_eq!(pool.put(1, 2, 1), Some(1));
        assert_eq!(pool.bytes, POOL_MAX_BYTES);
        assert_eq!(pool.entries, 1);
        let mut empty: SizePool<u8> = SizePool::new();
        assert_eq!(empty.put(POOL_MAX_BYTES + 1, 1, 0), Some(0));
        assert_eq!(empty.put(u64::MAX, 1, 0), Some(0));
        assert_eq!(empty.entries, 0);
        assert!(empty.by_len.is_empty());
    }

    #[test]
    fn would_accept_follows_the_limits_without_changing_the_pool() {
        let mut pool: SizePool<u8> = SizePool::new();
        assert!(pool.would_accept(1));
        assert!(pool.would_accept(POOL_MAX_BYTES));
        assert!(!pool.would_accept(POOL_MAX_BYTES + 1));
        assert!(!pool.would_accept(u64::MAX));
        assert_eq!(pool.entries, 0);
        assert!(pool.put(POOL_MAX_BYTES - 1, 1, 0).is_none());
        assert!(pool.would_accept(1));
        assert!(!pool.would_accept(2));
        for i in 0..POOL_MAX_ENTRIES - 1 {
            let _ = pool.put(0, i as u64, 0);
        }
        assert!(!pool.would_accept(0));
    }

    /// `retire` の試験用に、呼ばれた順を記録する。
    fn run_retire(
        pool: &mut SizePool<u8>,
        byte_len: u64,
        zero_ok: bool,
        calls: &mut Vec<&'static str>,
    ) -> Option<u8> {
        let pool = std::cell::RefCell::new(pool);
        let calls = std::cell::RefCell::new(calls);
        retire(
            byte_len,
            9_u8,
            |len| {
                calls.borrow_mut().push("accepts");
                pool.borrow().would_accept(len)
            },
            |_buffer: &mut u8| {
                calls.borrow_mut().push("zero");
                if zero_ok { Ok(()) } else { Err(()) }
            },
            |buffer| {
                calls.borrow_mut().push("put");
                pool.borrow_mut().put(byte_len, 1, buffer)
            },
        )
    }

    #[test]
    fn retire_zeroes_then_puts_when_the_pool_accepts() {
        let mut pool: SizePool<u8> = SizePool::new();
        let mut calls = Vec::new();
        assert_eq!(run_retire(&mut pool, 16, true, &mut calls), None);
        assert_eq!(calls, ["accepts", "zero", "put"]);
        assert_eq!(pool.take(16), Some((1, 9)));
    }

    #[test]
    fn retire_does_not_put_a_buffer_that_failed_to_zero() {
        let mut pool: SizePool<u8> = SizePool::new();
        let mut calls = Vec::new();
        assert_eq!(run_retire(&mut pool, 16, false, &mut calls), Some(9));
        assert_eq!(calls, ["accepts", "zero"]);
        assert_eq!(pool.entries, 0);
    }

    #[test]
    fn retire_does_not_zero_a_size_the_pool_will_not_accept() {
        let mut pool: SizePool<u8> = SizePool::new();
        let mut calls = Vec::new();
        assert_eq!(
            run_retire(&mut pool, POOL_MAX_BYTES + 1, true, &mut calls),
            Some(9)
        );
        assert_eq!(calls, ["accepts"]);
        assert_eq!(pool.entries, 0);
    }

    // ---- ロストの後の完了 callback（世代の違う登録。TASK-2932）----

    #[test]
    fn take_stale_splits_by_generation_and_returns_lost_once() {
        let seen: Seen = Arc::default();
        let (mut subs, _groups) = fake_table(&[0, 0, 0]);
        assert!(
            subs.register(1, 1, 1, recorder(&seen, 1), fake_state)
                .is_none()
        );
        assert!(
            subs.register(2, 2, 2, recorder(&seen, 2), fake_state)
                .is_none()
        );
        assert!(
            subs.register(3, 1, 1, recorder(&seen, 3), fake_state)
                .is_none()
        );

        call_all(subs.take_stale(2));
        assert_eq!(
            *seen.lock().unwrap(),
            [(1, CompletionState::Lost), (3, CompletionState::Lost)]
        );
        // 同じ世代の登録は残り、もう一度掃いても二重には呼ばれない。
        assert_eq!(subs.callbacks.len(), 1);
        call_all(subs.take_stale(2));
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_stale_registration_is_never_completed_even_when_the_group_is_done() {
        let seen: Seen = Arc::default();
        let (mut subs, groups) = fake_table(&[0]);
        assert!(
            subs.register(1, 1, 1, recorder(&seen, 1), fake_state)
                .is_none()
        );
        groups[0].store(1, Ordering::SeqCst);
        // 世代が違えば、列が完了していても `Complete` は渡さず `Lost` を渡す。
        call_all(subs.take_terminal(2, fake_state));
        assert_eq!(*seen.lock().unwrap(), [(1, CompletionState::Lost)]);
        assert!(subs.callbacks.is_empty());
    }

    #[test]
    fn a_stale_registration_is_lost_on_the_final_drain_too() {
        let seen: Seen = Arc::default();
        let (mut subs, groups) = fake_table(&[0]);
        assert!(
            subs.register(1, 1, 1, recorder(&seen, 1), fake_state)
                .is_none()
        );
        groups[0].store(1, Ordering::SeqCst);
        call_all(subs.take_all(2, fake_state));
        assert_eq!(*seen.lock().unwrap(), [(1, CompletionState::Lost)]);
    }

    #[test]
    fn sweeping_then_driving_calls_each_registration_exactly_once() {
        let seen: Seen = Arc::default();
        let (subs, groups) = fake_table(&[0, 0]);
        let table = Mutex::new(subs);
        let call = |callback: Callback, state| callback(state);
        register_table(&table, 1, 1, || 1, recorder(&seen, 1), fake_state, call);
        register_table(&table, 2, 2, || 1, recorder(&seen, 2), fake_state, call);
        groups[0].store(1, Ordering::SeqCst);
        groups[1].store(1, Ordering::SeqCst);

        sweep_stale_table(&table, 2, call);
        drive_table(&table, 2, || 2, fake_state, call);
        drive_table(&table, 2, || 2, fake_state, call);
        assert_eq!(
            *seen.lock().unwrap(),
            [(1, CompletionState::Lost), (2, CompletionState::Complete)]
        );
    }

    #[test]
    fn a_newer_registration_is_left_alone_by_an_older_reading() {
        let seen: Seen = Arc::default();
        let (subs, groups) = fake_table(&[1, 1]);
        let table = Mutex::new(subs);
        let call = |callback: Callback, state| callback(state);
        // 古い世代 1 の登録と、ロストの後に登録された新しい世代 2 の登録。列はどちらも完了済み。
        register_table(
            &table,
            1,
            1,
            || 1,
            recorder(&seen, 1),
            |_| GroupState::Pending,
            call,
        );
        register_table(
            &table,
            2,
            2,
            || 2,
            recorder(&seen, 2),
            |_| GroupState::Pending,
            call,
        );
        assert_eq!(lock_table(&table).callbacks.len(), 2);
        groups[0].store(1, Ordering::SeqCst);

        // 世代 1 を読んだ操作の駆動は、世代 2 の登録に触れない（`Lost` も `Complete` も渡さない）。
        drive_table(&table, 1, || 1, fake_state, call);
        assert_eq!(*seen.lock().unwrap(), [(1, CompletionState::Complete)]);
        assert_eq!(lock_table(&table).callbacks.len(), 1);
        // 世代 1 を読んだ掃き出しも同じ。
        sweep_stale_table(&table, 1, call);
        assert_eq!(lock_table(&table).callbacks.len(), 1);

        // 次の世代 2 の駆動で、通常の値が 1 回だけ届く。
        drive_table(&table, 2, || 2, fake_state, call);
        drive_table(&table, 2, || 2, fake_state, call);
        assert_eq!(
            *seen.lock().unwrap(),
            [
                (1, CompletionState::Complete),
                (2, CompletionState::Complete)
            ]
        );
    }

    #[test]
    fn stale_sweeping_and_the_final_drain_follow_the_same_ordering_rule() {
        let seen: Seen = Arc::default();
        let (mut subs, _groups) = fake_table(&[1, 1, 1]);
        assert!(
            subs.register(1, 1, 1, recorder(&seen, 1), |_| GroupState::Pending)
                .is_none()
        );
        assert!(
            subs.register(2, 2, 2, recorder(&seen, 2), |_| GroupState::Pending)
                .is_none()
        );
        assert!(
            subs.register(3, 3, 3, recorder(&seen, 3), |_| GroupState::Pending)
                .is_none()
        );
        // 世代 2 を読んだ掃き出しは、世代 1 だけを外す。
        call_all(subs.take_stale(2));
        assert_eq!(*seen.lock().unwrap(), [(1, CompletionState::Lost)]);
        assert_eq!(subs.callbacks.len(), 2);
        // 最後の掃き出し（Drop）では、世代 2 は今の世代と同じ扱いで通常の値、世代 3 も通常の値になる。
        call_all(subs.take_all(2, fake_state));
        assert_eq!(
            *seen.lock().unwrap(),
            [
                (1, CompletionState::Lost),
                (2, CompletionState::Complete),
                (3, CompletionState::Complete)
            ]
        );
        assert!(subs.callbacks.is_empty());
    }

    #[test]
    fn registering_with_an_older_generation_than_now_gets_lost_at_once() {
        let seen: Seen = Arc::default();
        let (subs, _groups) = fake_table(&[0]);
        let table = Mutex::new(subs);
        let call = |callback: Callback, state| callback(state);
        // 所有者の検査の後でロストと掃き出しが済んだ想定。錠の中で読んだ世代 2 が登録の世代 1 より大きい。
        register_table(&table, 1, 1, || 2, recorder(&seen, 1), fake_state, call);
        assert_eq!(*seen.lock().unwrap(), [(1, CompletionState::Lost)]);
        assert!(lock_table(&table).callbacks.is_empty());
    }

    /// 並行の試験で使う、各登録の呼ばれた回数と値。
    fn tally(seen: &Seen, count: u64) -> Vec<Vec<CompletionState>> {
        let mut by_tag = vec![Vec::new(); count as usize];
        for (tag, state) in seen.lock().unwrap().iter() {
            by_tag[*tag as usize].push(*state);
        }
        by_tag
    }

    #[test]
    fn a_concurrent_sweep_and_drives_call_each_registration_exactly_once() {
        const N: u64 = 16;
        for _ in 0..50 {
            let seen: Seen = Arc::default();
            let states = [1_u8; N as usize];
            let (subs, _groups) = fake_table(&states);
            let table = Mutex::new(subs);
            let generation = AtomicU64::new(1);
            let call = |callback: Callback, state| callback(state);
            for tag in 0..N {
                register_table(
                    &table,
                    tag + 1,
                    1,
                    || 1,
                    recorder(&seen, tag),
                    |_| GroupState::Pending,
                    call,
                );
            }
            let barrier = std::sync::Barrier::new(4);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    barrier.wait();
                    generation.store(2, Ordering::Release);
                    sweep_stale_table(&table, 2, call);
                });
                for _ in 0..3 {
                    scope.spawn(|| {
                        barrier.wait();
                        for _ in 0..4 {
                            drive_table(
                                &table,
                                generation.load(Ordering::Acquire),
                                || generation.load(Ordering::Acquire),
                                fake_state,
                                call,
                            );
                        }
                    });
                }
            });
            drive_table(&table, 2, || 2, fake_state, call);
            for calls in tally(&seen, N) {
                assert_eq!(calls.len(), 1, "{calls:?}");
                assert!(matches!(
                    calls[0],
                    CompletionState::Lost | CompletionState::Complete
                ));
            }
            assert!(lock_table(&table).callbacks.is_empty());
        }
    }

    #[test]
    #[cfg(feature = "fault-injection")]
    fn a_concurrent_loss_and_registrations_call_each_registration_exactly_once() {
        const N: u64 = 16;
        for _ in 0..50 {
            let seen: Seen = Arc::default();
            // 偶数番は完了済み、奇数番は未完了の列。
            let states: Vec<u8> = (0..N).map(|i| u8::from(i % 2 == 0)).collect();
            let (subs, _groups) = fake_table(&states);
            let table = Mutex::new(subs);
            let lost = LostState::default();
            let (generation, source) = (AtomicU64::new(1), AtomicU64::new(2));
            let call = |callback: Callback, state| callback(state);
            let barrier = std::sync::Barrier::new(3);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    barrier.wait();
                    if lost
                        .lose(DeviceLostReason::Unknown, &generation, &source)
                        .unwrap()
                    {
                        sweep_stale_table(&table, generation.load(Ordering::Acquire), call);
                    }
                });
                for half in 0..2_u64 {
                    let (seen, table, generation, barrier) = (&seen, &table, &generation, &barrier);
                    scope.spawn(move || {
                        barrier.wait();
                        for tag in (half * N / 2)..((half + 1) * N / 2) {
                            // 印の世代は 1（ロストの前に払い出された印）。
                            register_table(
                                table,
                                tag + 1,
                                1,
                                || generation.load(Ordering::Acquire),
                                recorder(seen, tag),
                                fake_state,
                                call,
                            );
                        }
                    });
                }
            });
            // 残りは最後の掃き出し。世代 2 を読む駆動で、古い世代の登録は `Lost` になる。
            drive_table(&table, 2, || 2, fake_state, call);
            for (tag, calls) in tally(&seen, N).into_iter().enumerate() {
                assert_eq!(calls.len(), 1, "tag {tag}: {calls:?}");
                if tag % 2 == 1 {
                    // 未完了の列は、ロストの前後どちらに登録しても `Lost`。
                    assert_eq!(calls[0], CompletionState::Lost);
                } else {
                    assert!(matches!(
                        calls[0],
                        CompletionState::Lost | CompletionState::Complete
                    ));
                }
            }
            assert!(lock_table(&table).callbacks.is_empty());
        }
    }

    #[test]
    fn the_generation_is_read_again_after_the_drive() {
        let generation = AtomicU64::new(1);
        let seen_by_drive = Mutex::new(None);
        let used = driven_generation(
            |g0| {
                *seen_by_drive.lock().unwrap() = Some(g0);
                // 駆動中の callback が再入して世代を進めた想定。
                generation.store(2, Ordering::Release);
            },
            || generation.load(Ordering::Acquire),
        );
        assert_eq!(*seen_by_drive.lock().unwrap(), Some(1));
        assert_eq!(used, 2);
        // 動かなければ同じ値。
        assert_eq!(driven_generation(|_| {}, || 5), 5);
    }

    #[test]
    fn remove_issued_matches_the_issue_generation_not_the_current_one() {
        // 項目は (払い出しの世代, 中身)。device の今の世代は引数に現れない。
        let mut map: HashMap<u64, (u64, &str)> = HashMap::new();
        map.insert(1, (1, "a"));
        map.insert(2, (2, "b"));
        let generation_of = |entry: &(u64, &str)| entry.0;

        // 世代が違う・表に無い識別子は何も外さない。
        assert_eq!(remove_issued(&mut map, 1, 2, generation_of), None);
        assert_eq!(remove_issued(&mut map, 9, 1, generation_of), None);
        assert_eq!(map.len(), 2);
        // 一致すれば外れ、2 回目は何も起きない。別の項目は残る。
        assert_eq!(remove_issued(&mut map, 1, 1, generation_of), Some((1, "a")));
        assert_eq!(remove_issued(&mut map, 1, 1, generation_of), None);
        assert_eq!(map.len(), 1);
        assert!(map.contains_key(&2));
    }

    #[test]
    fn remove_issued_ignores_forged_ids_and_an_empty_table() {
        let generation_of = |entry: &(u64, &str)| entry.0;
        // 空の表では、どの識別子・世代でも何も外さず、panic もしない。
        let mut empty: HashMap<u64, (u64, &str)> = HashMap::new();
        assert_eq!(remove_issued(&mut empty, 0, 0, generation_of), None);
        assert_eq!(
            remove_issued(&mut empty, u64::MAX, u64::MAX, generation_of),
            None
        );
        // 偽造の識別子は、表の別の項目を巻き込まない。
        let mut map: HashMap<u64, (u64, &str)> = HashMap::new();
        map.insert(1, (1, "a"));
        assert_eq!(remove_issued(&mut map, u64::MAX, 1, generation_of), None);
        assert_eq!(map.get(&1), Some(&(1, "a")));
    }

    #[test]
    fn a_reentrant_loss_in_the_first_callback_turns_the_second_into_lost() {
        let seen: Seen = Arc::default();
        let (mut subs, _groups) = fake_table(&[1, 1]);
        let generation = Arc::new(AtomicU64::new(1));
        // 1 件目は呼ばれたときに世代を進める（ロストへの再入の見立て）。
        let advance = {
            let (seen, generation) = (Arc::clone(&seen), Arc::clone(&generation));
            Box::new(move |state| {
                seen.lock().unwrap().push((1, state));
                generation.store(2, Ordering::Release);
            }) as Callback
        };
        subs.callbacks.push((1, 1, advance));
        subs.callbacks.push((2, 1, recorder(&seen, 2)));
        subs.callbacks.push((3, 2, recorder(&seen, 3)));

        // 世代 1 の読みで取り出す。世代 2 の登録は新しいので残る。
        let ready = subs.take_terminal(1, fake_state);
        assert_eq!(ready.len(), 2);
        assert_eq!(subs.callbacks.len(), 1);
        let read = || generation.load(Ordering::Acquire);
        assert!(run_callbacks(ready, read, |callback, state| callback(state)).is_none());

        // 1 件目は先に決めた `Complete` のまま、2 件目は `Lost`。各 1 回。
        assert_eq!(
            *seen.lock().unwrap(),
            [(1, CompletionState::Complete), (2, CompletionState::Lost)]
        );
    }

    #[test]
    fn take_next_does_not_move_an_exhausted_counter() {
        let counter = AtomicU64::new(u64::MAX);
        assert_eq!(take_next(&counter), None);
        assert_eq!(counter.load(Ordering::Relaxed), u64::MAX);
    }

    // ---- create_pipeline の純粋な部分（TASK-773 のポインタ。device に触らない） ----

    fn constant(index: u32, value: FunctionConstantValue) -> FunctionConstant {
        FunctionConstant { index, value }
    }

    #[test]
    fn classify_accepts_msl_and_msl_specialized() {
        let (source, entry, constants, specialized) =
            classify_pipeline_input(&PipelineInput::Msl {
                source: "src",
                entry_point: "k",
            })
            .unwrap();
        assert_eq!(
            (source, entry, constants.len(), specialized),
            ("src", "k", 0, false)
        );

        let given = [constant(2, FunctionConstantValue::U32(5))];
        let (source, entry, constants, specialized) =
            classify_pipeline_input(&PipelineInput::MslSpecialized {
                source: "s2",
                entry_point: "e2",
                function_constants: &given,
            })
            .unwrap();
        assert_eq!(
            (source, entry, constants.len(), specialized),
            ("s2", "e2", 1, true)
        );
        assert_eq!(constants[0].index, 2);
    }

    /// 定数が空の `MslSpecialized` は、`Msl` と区別できる（特殊化の API へ進む印が立つ）。
    #[test]
    fn classify_distinguishes_empty_msl_specialized_from_msl() {
        let (_, _, msl_constants, msl_specialized) = classify_pipeline_input(&PipelineInput::Msl {
            source: "s",
            entry_point: "k",
        })
        .unwrap();
        let (_, _, spec_constants, spec_specialized) =
            classify_pipeline_input(&PipelineInput::MslSpecialized {
                source: "s",
                entry_point: "k",
                function_constants: &[],
            })
            .unwrap();
        assert!(msl_constants.is_empty() && spec_constants.is_empty());
        assert!(!msl_specialized);
        assert!(spec_specialized);
    }

    #[test]
    fn classify_marks_wgsl_unsupported() {
        let inputs = [PipelineInput::Wgsl {
            source: "s",
            entry_point: "k",
        }];
        for input in &inputs {
            let r = classify_pipeline_input(input);
            assert!(
                matches!(
                    r,
                    Err(ContractError::Unsupported {
                        op: "create_pipeline",
                        backend: BackendKind::Metal
                    })
                ),
                "{input:?}: {r:?}"
            );
        }
    }

    #[test]
    fn classify_accepts_option_variants_like_their_plain_forms() {
        let constants = [constant(0, FunctionConstantValue::U32(7))];
        let (source, entry, found, specialized) =
            classify_pipeline_input(&PipelineInput::MslWithOptions {
                source: "src-a",
                entry_point: "ka",
                math_mode: MslMathMode::Safe,
            })
            .expect("MslWithOptions");
        assert_eq!(
            (source, entry, found.len(), specialized),
            ("src-a", "ka", 0, false)
        );
        let (source, entry, found, specialized) =
            classify_pipeline_input(&PipelineInput::MslSpecializedWithOptions {
                source: "src-b",
                entry_point: "kb",
                function_constants: &constants,
                math_mode: MslMathMode::Fast,
                float_functions: MslFloatFunctions::Precise,
            })
            .expect("MslSpecializedWithOptions");
        assert_eq!(
            (source, entry, found.len(), specialized),
            ("src-b", "kb", 1, true)
        );
        let (_, _, found, specialized) =
            classify_pipeline_input(&PipelineInput::MslSpecializedWithOptions {
                source: "s",
                entry_point: "k",
                function_constants: &[],
                math_mode: MslMathMode::Fast,
                float_functions: MslFloatFunctions::Fast,
            })
            .expect("empty constants");
        assert!(found.is_empty() && specialized);
    }

    #[test]
    fn compile_plan_sets_only_safe_math_and_precise_functions() {
        // COMP-99
        let plan = |input: PipelineInput<'_>| compile_plan(&input).expect("plan");
        assert_eq!(
            plan(PipelineInput::Msl {
                source: "s",
                entry_point: "k"
            }),
            CompilePlan::default()
        );
        assert_eq!(
            plan(PipelineInput::MslSpecialized {
                source: "s",
                entry_point: "k",
                function_constants: &[]
            }),
            CompilePlan::default()
        );
        for (mode, safe_math) in [(MslMathMode::Safe, true), (MslMathMode::Fast, false)] {
            assert_eq!(
                plan(PipelineInput::MslWithOptions {
                    source: "s",
                    entry_point: "k",
                    math_mode: mode,
                }),
                CompilePlan {
                    safe_math,
                    precise_functions: false
                }
            );
            for (functions, precise_functions) in [
                (MslFloatFunctions::Precise, true),
                (MslFloatFunctions::Fast, false),
            ] {
                assert_eq!(
                    plan(PipelineInput::MslSpecializedWithOptions {
                        source: "s",
                        entry_point: "k",
                        function_constants: &[],
                        math_mode: mode,
                        float_functions: functions,
                    }),
                    CompilePlan {
                        safe_math,
                        precise_functions
                    }
                );
            }
        }
    }

    #[test]
    fn classify_rejects_other_languages_and_names_the_variant() {
        let words = [0_u32; 1];
        let bytes = [0_u8; 1];
        let cases = [
            (
                PipelineInput::SpirV {
                    words: &words,
                    entry_point: "k",
                },
                "SpirV",
            ),
            (
                PipelineInput::CudaC {
                    source: "s",
                    entry_point: "k",
                },
                "CudaC",
            ),
            (
                PipelineInput::Ptx {
                    source: "s",
                    entry_point: "k",
                },
                "Ptx",
            ),
            (
                PipelineInput::Dxil {
                    bytes: &bytes,
                    entry_point: "k",
                },
                "Dxil",
            ),
        ];
        for (input, name) in &cases {
            match classify_pipeline_input(input) {
                Err(ContractError::ArtifactRejected { kind, reason }) => {
                    assert_eq!(kind, "unsupported-input");
                    assert_eq!(
                        reason,
                        format!(
                            "pipeline input {name} is not accepted by the Metal backend; accepted inputs are Msl, MslSpecialized, MslWithOptions and MslSpecializedWithOptions"
                        )
                    );
                }
                other => panic!("{name}: {other:?}"),
            }
        }
    }

    #[test]
    fn slots_empty_and_distinct_pass_duplicates_are_invalid_argument() {
        assert!(check_unique_slots(&[]).is_ok());
        assert!(check_unique_slots(&[0, 1, 4, u32::MAX]).is_ok());
        for slots in [&[3_u32, 3][..], &[0, 1, 2, 1], &[7, 0, 7]] {
            let r = check_unique_slots(slots);
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
        }
        let Err(ContractError::InvalidArgument(msg)) = check_unique_slots(&[0, 5, 5]) else {
            panic!("expected InvalidArgument");
        };
        assert!(msg.contains('5'), "{msg}");
    }

    #[test]
    fn duplicate_constant_indexes_are_invalid_argument() {
        let ok = [
            constant(0, FunctionConstantValue::U32(1)),
            constant(1, FunctionConstantValue::Bool(true)),
        ];
        assert!(check_unique_constants(&[]).is_ok());
        assert!(check_unique_constants(&ok).is_ok());
        let dup = [
            constant(4, FunctionConstantValue::U32(1)),
            constant(4, FunctionConstantValue::Bool(false)),
        ];
        let r = check_unique_constants(&dup);
        assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
        assert!(matches!(
            prepare_constants(&dup),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn constant_index_above_msl_limit_is_invalid_argument() {
        let at = |i| [constant(i, FunctionConstantValue::U32(1))];
        assert!(check_constant_index_range(&at(0)).is_ok());
        assert!(check_constant_index_range(&at(MAX_FUNCTION_CONSTANT_INDEX)).is_ok());
        assert!(prepare_constants(&at(65535)).is_ok());
        for bad in [65536, u32::MAX] {
            let r = check_constant_index_range(&at(bad));
            assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
            let r = prepare_constants(&at(bad));
            let Err(ContractError::InvalidArgument(msg)) = r else {
                panic!("{r:?}");
            };
            assert!(msg.contains(&bad.to_string()), "{msg}");
        }
        // 重複と範囲外の両方があるときは、範囲外を先に返す。
        let both = [
            constant(65536, FunctionConstantValue::U32(1)),
            constant(65536, FunctionConstantValue::U32(2)),
        ];
        let Err(ContractError::InvalidArgument(msg)) = prepare_constants(&both) else {
            panic!();
        };
        assert!(msg.contains("out of range"), "{msg}");
    }

    #[test]
    fn constant_wire_maps_u32_and_bool() {
        for v in [0_u32, 1, u32::MAX] {
            let (kind, bytes) = constant_wire(&FunctionConstantValue::U32(v)).unwrap();
            assert_eq!(kind, ConstantKind::UInt);
            assert_eq!(bytes, v.to_ne_bytes());
            assert_eq!(bytes.len(), kind.byte_len());
        }
        for (v, byte) in [(false, 0_u8), (true, 1)] {
            let (kind, bytes) = constant_wire(&FunctionConstantValue::Bool(v)).unwrap();
            assert_eq!(kind, ConstantKind::Bool);
            assert_eq!(bytes, [byte]);
            assert_eq!(bytes.len(), kind.byte_len());
        }
    }

    #[test]
    fn missing_required_lists_absent_required_indexes_in_order() {
        let declared = [(3, true), (0, true), (1, false), (2, true)];
        assert_eq!(missing_required_constants(&declared, &[2]), vec![0, 3]);
    }

    #[test]
    fn missing_required_is_empty_when_all_required_are_provided() {
        let declared = [(0, true), (1, true)];
        assert!(missing_required_constants(&declared, &[1, 0]).is_empty());
    }

    #[test]
    fn missing_required_ignores_optional_declarations() {
        let declared = [(0, false), (1, false)];
        assert!(missing_required_constants(&declared, &[]).is_empty());
    }

    #[test]
    fn missing_required_does_not_object_to_undeclared_provided_index() {
        let declared = [(0, true)];
        assert!(missing_required_constants(&declared, &[0, 7, 65535]).is_empty());
    }

    #[test]
    fn missing_required_with_no_declarations_is_empty() {
        assert!(missing_required_constants(&[], &[]).is_empty());
        assert!(missing_required_constants(&[], &[1]).is_empty());
    }

    #[test]
    fn missing_required_reason_names_the_indexes() {
        assert_eq!(
            missing_required_reason(&[1]),
            "required function constant at index 1 was not provided"
        );
        assert_eq!(
            missing_required_reason(&[0, 3]),
            "required function constant at index 0, 3 was not provided"
        );
    }

    #[test]
    fn prepare_constants_keeps_order_index_and_kind() {
        let given = [
            constant(9, FunctionConstantValue::Bool(true)),
            constant(0, FunctionConstantValue::U32(0)),
        ];
        let prepared = prepare_constants(&given).unwrap();
        assert_eq!(prepared.len(), 2);
        assert_eq!((prepared[0].0, prepared[0].1), (9, ConstantKind::Bool));
        assert_eq!((prepared[1].0, prepared[1].1), (0, ConstantKind::UInt));
        assert!(prepare_constants(&[]).unwrap().is_empty());
    }
    const KEY_VERSION: u64 = 0x1234_5678_9abc_def0;

    fn key(input: &PipelineInput<'_>, bounds_checked: bool) -> CacheKey {
        metal_cache_key(input, bounds_checked, KEY_VERSION).expect("an MSL input has a key")
    }

    fn with_options(source: &'static str, math_mode: MslMathMode) -> PipelineInput<'static> {
        PipelineInput::MslWithOptions {
            source,
            entry_point: "k",
            math_mode,
        }
    }

    /// 同じ入力で 2 回組み立てたキーが一致する（TASK-501 のポインタ）。
    #[test]
    fn cache_key_is_the_same_for_the_same_input() {
        let input = with_options("kernel void k() {}", MslMathMode::Safe);
        assert_eq!(key(&input, true), key(&input, true));
        assert_eq!(key(&input, false), key(&input, false));
    }

    /// 数学モード・ソース・`bounds_checked` を 1 つだけ変えると、対応する欄だけが変わる。
    #[test]
    fn changing_one_input_changes_only_its_field() {
        let base = key(
            &with_options("kernel void k() {}", MslMathMode::Safe),
            false,
        );
        let fast = key(
            &with_options("kernel void k() {}", MslMathMode::Fast),
            false,
        );
        assert_ne!(base.options_hash, fast.options_hash);
        assert_eq!(
            CacheKey {
                options_hash: base.options_hash,
                ..fast
            },
            base
        );
        let other = key(
            &with_options("kernel void k() { }", MslMathMode::Safe),
            false,
        );
        assert_ne!(base.source_hash, other.source_hash);
        assert_eq!(
            CacheKey {
                source_hash: base.source_hash,
                ..other
            },
            base
        );
        let checked = key(&with_options("kernel void k() {}", MslMathMode::Safe), true);
        assert!(checked.bounds_checked && !base.bounds_checked);
        assert_eq!(
            CacheKey {
                bounds_checked: false,
                ..checked
            },
            base
        );
    }

    /// 4 つの入力の欄の値（ART-83 のポインタ）。
    #[test]
    fn cache_key_fields_for_each_msl_input() {
        const SRC: &str = "kernel void k() {}";
        let constants = [
            FunctionConstant {
                index: 0,
                value: FunctionConstantValue::U32(7),
            },
            FunctionConstant {
                index: 3,
                value: FunctionConstantValue::Bool(true),
            },
        ];
        let cases: [(PipelineInput<'_>, &str, &str); 5] = [
            (
                PipelineInput::Msl {
                    source: SRC,
                    entry_point: "k",
                },
                "fast-math(default)",
                "entry=k",
            ),
            (
                PipelineInput::MslSpecialized {
                    source: SRC,
                    entry_point: "k",
                    function_constants: &constants,
                },
                "fast-math(default)",
                "entry=k;idx=0:U32(7);idx=3:Bool(true)",
            ),
            (
                with_options(SRC, MslMathMode::Safe),
                "math_mode=Safe",
                "entry=k",
            ),
            (
                PipelineInput::MslSpecializedWithOptions {
                    source: SRC,
                    entry_point: "k",
                    function_constants: &constants,
                    math_mode: MslMathMode::Safe,
                    float_functions: MslFloatFunctions::Precise,
                },
                "math_mode=Safe;float_functions=Precise",
                "entry=k;idx=0:U32(7);idx=3:Bool(true)",
            ),
            (
                PipelineInput::MslSpecializedWithOptions {
                    source: SRC,
                    entry_point: "k",
                    function_constants: &constants,
                    math_mode: MslMathMode::Fast,
                    float_functions: MslFloatFunctions::Fast,
                },
                "math_mode=Fast;float_functions=Fast",
                "entry=k;idx=0:U32(7);idx=3:Bool(true)",
            ),
        ];
        for (input, options, specialization) in &cases {
            let k = key(input, false);
            assert_eq!(k.compiler_id, "metal", "{input:?}");
            assert_eq!(k.target, "metal-msl", "{input:?}");
            assert_eq!(k.source_hash, sha256_u64(SRC.as_bytes()), "{input:?}");
            assert_eq!(k.options_hash, sha256_u64(options.as_bytes()), "{input:?}");
            assert_eq!(
                k.specialization_hash,
                sha256_u64(specialization.as_bytes()),
                "{input:?}"
            );
            assert_eq!(k.compiler_version, KEY_VERSION, "{input:?}");
            assert_eq!(k.driver_version, Some(KEY_VERSION), "{input:?}");
        }
    }

    /// `MslSpecializedWithOptions` のキーは、ほかの 3 つの入力のキーと別で、関数の精度だけを変えても別になる。
    #[test]
    fn specialized_with_options_keys_do_not_mix_with_other_inputs() {
        const SRC: &str = "kernel void k() {}";
        let swo = |math_mode, float_functions| {
            key(
                &PipelineInput::MslSpecializedWithOptions {
                    source: SRC,
                    entry_point: "k",
                    function_constants: &[],
                    math_mode,
                    float_functions,
                },
                false,
            )
        };
        let others = [
            key(
                &PipelineInput::Msl {
                    source: SRC,
                    entry_point: "k",
                },
                false,
            ),
            key(
                &PipelineInput::MslSpecialized {
                    source: SRC,
                    entry_point: "k",
                    function_constants: &[],
                },
                false,
            ),
            key(&with_options(SRC, MslMathMode::Safe), false),
            key(&with_options(SRC, MslMathMode::Fast), false),
        ];
        for mode in [MslMathMode::Safe, MslMathMode::Fast] {
            let precise = swo(mode, MslFloatFunctions::Precise);
            let fast = swo(mode, MslFloatFunctions::Fast);
            assert_ne!(precise, fast, "{mode:?}");
            for other in &others {
                assert_ne!(&precise, other, "{mode:?}");
                assert_ne!(&fast, other, "{mode:?}");
            }
        }
    }

    /// MSL でない入力にはキーが無い。
    #[test]
    fn non_msl_inputs_have_no_cache_key() {
        let inputs = [
            PipelineInput::SpirV {
                words: &[],
                entry_point: "k",
            },
            PipelineInput::CudaC {
                source: "",
                entry_point: "k",
            },
            PipelineInput::Ptx {
                source: "",
                entry_point: "k",
            },
            PipelineInput::Dxil {
                bytes: &[],
                entry_point: "k",
            },
            PipelineInput::Wgsl {
                source: "",
                entry_point: "k",
            },
        ];
        for input in &inputs {
            assert!(
                metal_cache_key(input, false, KEY_VERSION).is_none(),
                "{input:?}"
            );
        }
    }

    /// 版の欄の値は、OS の版の文字列と device 名を NUL でつないだ文字列の `sha256_u64`。
    #[test]
    fn cache_key_version_joins_os_version_and_device_name_with_nul() {
        assert_eq!(cache_key_version("os", "gpu"), sha256_u64(b"os\0gpu"));
        assert_ne!(
            cache_key_version("os", "gpu"),
            cache_key_version("os2", "gpu")
        );
        assert_ne!(
            cache_key_version("os", "gpu"),
            cache_key_version("os", "gpu2")
        );
        assert_ne!(cache_key_version("a", "bc"), cache_key_version("ab", "c"));
    }
}

#[cfg(test)]
mod copy_clear_check_tests {
    //! バッファのコピー・クリアの記録の時点の照らしと、投入の時点の並びの切り方・確かめの固定
    //! （device に触らない。どの OS でも流れる）。TASK-610 のポインタ。
    //!
    //! 確かめるのは純粋な関数 `check_copy_record`・`check_clear_record`・`split_record_segments`・
    //! `check_recorded_transfers`。エラーは variant と、操作の名前・用途の値の名前などの語の `contains` だけで照らす。
    use super::*;

    const LEN: u64 = 64;
    const GEN: u64 = 1;

    /// 引き直しに成功した、表の項目のあるハンドル（世代と大きさが合い、同じ device）。
    fn operand(buffer_id: u64, usage: BufferUsage) -> TransferOperand {
        TransferOperand {
            same_device: true,
            entry: Some(TransferEntry {
                buffer_id,
                generation: GEN,
                generation_matches: true,
                size_matches: true,
                usage,
                allocation_len: LEN,
            }),
        }
    }

    fn src() -> TransferOperand {
        operand(1, BufferUsage::DOWNLOAD)
    }

    fn dst() -> TransferOperand {
        operand(2, BufferUsage::UPLOAD)
    }

    fn other_device(mut o: TransferOperand) -> TransferOperand {
        o.same_device = false;
        o
    }

    fn without_entry(mut o: TransferOperand) -> TransferOperand {
        o.entry = None;
        o
    }

    fn stale_generation(mut o: TransferOperand) -> TransferOperand {
        if let Some(entry) = o.entry.as_mut() {
            entry.generation_matches = false;
        }
        o
    }

    fn wrong_size(mut o: TransferOperand) -> TransferOperand {
        if let Some(entry) = o.entry.as_mut() {
            entry.size_matches = false;
        }
        o
    }

    fn with_usage(mut o: TransferOperand, usage: BufferUsage) -> TransferOperand {
        if let Some(entry) = o.entry.as_mut() {
            entry.usage = usage;
        }
        o
    }

    fn assert_invalid<T: std::fmt::Debug>(result: Result<T, ContractError>, needle: &str) {
        match result {
            Err(ContractError::InvalidArgument(msg)) => {
                assert!(msg.contains(needle), "{msg:?} lacks {needle:?}")
            }
            other => panic!("expected InvalidArgument containing {needle:?}, got {other:?}"),
        }
    }

    fn assert_mismatch<T: std::fmt::Debug>(result: Result<T, ContractError>) {
        assert!(
            matches!(result, Err(ContractError::DeviceMismatch)),
            "{result:?}"
        );
    }

    #[test]
    fn copy_passes_and_records_the_operands() {
        let record = check_copy_record(src(), 4, dst(), 8, 16).expect("copy");
        assert_eq!(
            record,
            Some(TransferRecord::Copy {
                src: RecordedBuffer {
                    buffer_id: 1,
                    generation: GEN
                },
                src_offset: 4,
                dst: RecordedBuffer {
                    buffer_id: 2,
                    generation: GEN
                },
                dst_offset: 8,
                size: 16,
            })
        );
    }

    #[test]
    fn clear_passes_and_records_the_operand() {
        let record = check_clear_record(dst(), 4, 16).expect("clear");
        assert_eq!(
            record,
            Some(TransferRecord::Clear {
                buffer: RecordedBuffer {
                    buffer_id: 2,
                    generation: GEN
                },
                offset: 4,
                size: 16,
            })
        );
    }

    #[test]
    fn copy_rejects_each_row() {
        assert_mismatch(check_copy_record(other_device(src()), 0, dst(), 0, 4));
        assert_mismatch(check_copy_record(src(), 0, other_device(dst()), 0, 4));
        assert_invalid(
            check_copy_record(without_entry(src()), 0, dst(), 0, 4),
            "table",
        );
        assert_invalid(
            check_copy_record(src(), 0, stale_generation(dst()), 0, 4),
            "generation",
        );
        assert_invalid(
            check_copy_record(wrong_size(src()), 0, dst(), 0, 4),
            "size does not match",
        );
        assert_invalid(
            check_copy_record(with_usage(src(), BufferUsage::UPLOAD), 0, dst(), 0, 4),
            "DOWNLOAD",
        );
        assert_invalid(
            check_copy_record(src(), 0, with_usage(dst(), BufferUsage::DOWNLOAD), 0, 4),
            "UPLOAD",
        );
        assert_invalid(
            check_copy_record(src(), LEN, dst(), 0, 4),
            "buffer range end",
        );
        assert_invalid(
            check_copy_record(src(), 0, dst(), LEN - 4, 8),
            "buffer range end",
        );
        assert_invalid(check_copy_record(src(), 2, dst(), 0, 4), "multiples");
        assert_invalid(check_copy_record(src(), 0, dst(), 6, 4), "multiples");
        assert_invalid(check_copy_record(src(), 0, dst(), 0, 6), "multiples");
        let same = operand(1, BufferUsage::DOWNLOAD | BufferUsage::UPLOAD);
        assert_invalid(check_copy_record(same, 0, same, 32, 4), "different buffers");
    }

    #[test]
    fn clear_rejects_each_row() {
        assert_mismatch(check_clear_record(other_device(dst()), 0, 4));
        assert_invalid(check_clear_record(without_entry(dst()), 0, 4), "table");
        assert_invalid(
            check_clear_record(stale_generation(dst()), 0, 4),
            "generation",
        );
        assert_invalid(
            check_clear_record(wrong_size(dst()), 0, 4),
            "size does not match",
        );
        assert_invalid(
            check_clear_record(with_usage(dst(), BufferUsage::DOWNLOAD), 0, 4),
            "UPLOAD",
        );
        assert_invalid(check_clear_record(dst(), LEN, 4), "buffer range end");
        assert_invalid(check_clear_record(dst(), 2, 4), "multiples");
        assert_invalid(check_clear_record(dst(), 0, 6), "multiples");
    }

    #[test]
    fn copy_reports_the_earlier_row_when_two_adjacent_rows_apply() {
        // 2 と 3: 元の表に無く、先は別の device。
        assert_mismatch(check_copy_record(
            without_entry(src()),
            0,
            other_device(dst()),
            0,
            4,
        ));
        // 3 と 4: 先の表に無く、元の用途が足りない。
        assert_invalid(
            check_copy_record(
                with_usage(src(), BufferUsage::UPLOAD),
                0,
                without_entry(dst()),
                0,
                4,
            ),
            "table",
        );
        // 4 と 5: 用途が足りず、範囲の外。
        assert_invalid(
            check_copy_record(with_usage(src(), BufferUsage::UPLOAD), LEN, dst(), 0, 4),
            "DOWNLOAD",
        );
        // 5 と 6: 範囲の外で、整列もしていない。
        assert_invalid(
            check_copy_record(src(), LEN + 1, dst(), 0, 4),
            "buffer range end",
        );
        // 6 と 7: 整列しておらず、同じバッファ。
        let same = operand(1, BufferUsage::DOWNLOAD | BufferUsage::UPLOAD);
        assert_invalid(check_copy_record(same, 2, same, 2, 4), "multiples");
        // 7 と 8: 同じバッファで、長さ 0。
        assert_invalid(check_copy_record(same, 0, same, 0, 0), "different buffers");
    }

    #[test]
    fn clear_reports_the_earlier_row_when_two_adjacent_rows_apply() {
        // 2 と 3。
        assert_mismatch(check_clear_record(other_device(without_entry(dst())), 0, 4));
        // 3 と 4。
        assert_invalid(
            check_clear_record(
                without_entry(with_usage(dst(), BufferUsage::DOWNLOAD)),
                0,
                4,
            ),
            "table",
        );
        // 4 と 5。
        assert_invalid(
            check_clear_record(with_usage(dst(), BufferUsage::DOWNLOAD), LEN, 4),
            "UPLOAD",
        );
        // 5 と 6。
        assert_invalid(check_clear_record(dst(), LEN + 1, 4), "buffer range end");
    }

    #[test]
    fn u64_overflow_is_rejected() {
        assert_invalid(
            check_copy_record(src(), u64::MAX - 3, dst(), 0, 8),
            "overflows",
        );
        assert_invalid(
            check_copy_record(src(), 0, dst(), u64::MAX - 3, 8),
            "overflows",
        );
        assert_invalid(check_clear_record(dst(), u64::MAX - 3, 8), "overflows");
    }

    #[test]
    fn zero_length_records_nothing_unless_an_earlier_row_applies() {
        assert_eq!(check_copy_record(src(), 0, dst(), 0, 0).unwrap(), None);
        assert_eq!(check_copy_record(src(), LEN, dst(), 0, 0).unwrap(), None);
        assert_eq!(check_clear_record(dst(), 0, 0).unwrap(), None);
        assert_mismatch(check_copy_record(other_device(src()), 0, dst(), 0, 0));
        assert_invalid(
            check_copy_record(without_entry(src()), 0, dst(), 0, 0),
            "table",
        );
        assert_invalid(
            check_copy_record(with_usage(src(), BufferUsage::UPLOAD), 0, dst(), 0, 0),
            "DOWNLOAD",
        );
        assert_invalid(
            check_copy_record(src(), LEN + 4, dst(), 0, 0),
            "buffer range end",
        );
        assert_invalid(check_copy_record(src(), 2, dst(), 0, 0), "multiples");
        assert_invalid(
            check_clear_record(with_usage(dst(), BufferUsage::DOWNLOAD), 0, 0),
            "UPLOAD",
        );
        assert_invalid(check_clear_record(dst(), LEN + 4, 0), "buffer range end");
        assert_invalid(check_clear_record(dst(), 2, 0), "multiples");
    }

    #[test]
    fn usage_rejections_name_the_operation_and_the_missing_usage() {
        for (result, usage) in [
            (
                check_copy_record(with_usage(src(), BufferUsage::UPLOAD), 0, dst(), 0, 4),
                "DOWNLOAD",
            ),
            (
                check_copy_record(src(), 0, with_usage(dst(), BufferUsage::DOWNLOAD), 0, 4),
                "UPLOAD",
            ),
        ] {
            assert_invalid(result.clone(), "copy_buffer_to_buffer");
            assert_invalid(result, usage);
        }
        let cleared = check_clear_record(with_usage(dst(), BufferUsage::DOWNLOAD), 0, 4);
        assert_invalid(cleared.clone(), "clear_buffer");
        assert_invalid(cleared, "UPLOAD");
    }

    fn dispatch(pipeline: u64) -> EncoderRecord {
        EncoderRecord::Dispatch(DispatchRecord {
            pipeline,
            bindings: Vec::new(),
            constants: Vec::new(),
            dispatch_dims: [1, 1, 1],
            threads_per_threadgroup: [1, 1, 1],
            threadgroup_memory: Vec::new(),
        })
    }

    fn clear(buffer_id: u64) -> EncoderRecord {
        EncoderRecord::Transfer(TransferRecord::Clear {
            buffer: RecordedBuffer {
                buffer_id,
                generation: GEN,
            },
            offset: 0,
            size: 4,
        })
    }

    fn as_dispatch(record: &EncoderRecord) -> DispatchRecord {
        match record {
            EncoderRecord::Dispatch(d) => d.clone(),
            other => panic!("expected a dispatch, got {other:?}"),
        }
    }

    fn as_transfer(record: &EncoderRecord) -> TransferRecord {
        match record {
            EncoderRecord::Transfer(t) => t.clone(),
            other => panic!("expected a transfer, got {other:?}"),
        }
    }

    #[test]
    fn segments_keep_the_record_order_and_group_the_same_kind() {
        assert!(split_record_segments(Vec::new()).is_empty());
        let records = vec![
            clear(1),
            clear(2),
            dispatch(1),
            dispatch(2),
            dispatch(3),
            clear(3),
            dispatch(4),
        ];
        let segments = split_record_segments(records.clone());
        assert_eq!(
            segments,
            vec![
                RecordSegment::Transfer(vec![as_transfer(&records[0]), as_transfer(&records[1])]),
                RecordSegment::Compute(vec![
                    as_dispatch(&records[2]),
                    as_dispatch(&records[3]),
                    as_dispatch(&records[4]),
                ]),
                RecordSegment::Transfer(vec![as_transfer(&records[5])]),
                RecordSegment::Compute(vec![as_dispatch(&records[6])]),
            ]
        );
    }

    fn recorded(buffer_id: u64, generation: u64) -> RecordedBuffer {
        RecordedBuffer {
            buffer_id,
            generation,
        }
    }

    fn copy_of(src: RecordedBuffer, dst: RecordedBuffer) -> TransferRecord {
        TransferRecord::Copy {
            src,
            src_offset: 0,
            dst,
            dst_offset: 0,
            size: 4,
        }
    }

    /// 投入が触るバッファの一覧に、dispatch の束縛の全部、コピーの元と先、クリアの対象が、並びの順に 1 回ずつ入る。
    /// 記録先が 2 つ（`submit_many`）でも、どちらの記録のバッファも入る。
    #[test]
    fn touched_buffers_cover_bindings_copies_and_clears_once_in_order() {
        assert!(touched_buffer_ids(&[]).is_empty());
        assert!(touched_buffer_ids(&[Vec::new(), Vec::new()]).is_empty());
        let bound = |ids: &[u64]| DispatchRecord {
            pipeline: 1,
            bindings: ids
                .iter()
                .zip(0..)
                .map(|(id, slot)| RecordedBinding {
                    slot,
                    buffer_id: *id,
                    generation: GEN,
                    offset: 0,
                })
                .collect(),
            constants: Vec::new(),
            dispatch_dims: [1, 1, 1],
            threads_per_threadgroup: [1, 1, 1],
            threadgroup_memory: Vec::new(),
        };
        let clear_of = |id| TransferRecord::Clear {
            buffer: recorded(id, GEN),
            offset: 0,
            size: 4,
        };
        let first = split_record_segments(vec![
            bound(&[11, 12]).into(),
            bound(&[13, 11]).into(),
            copy_of(recorded(21, GEN), recorded(22, GEN)).into(),
            clear_of(31).into(),
            bound(&[14]).into(),
        ]);
        let second = split_record_segments(vec![
            copy_of(recorded(22, GEN), recorded(41, GEN)).into(),
            clear_of(12).into(),
            clear_of(42).into(),
        ]);
        assert_eq!(
            touched_buffer_ids(&[first, second]),
            [11, 12, 13, 21, 22, 31, 14, 41, 42]
        );
    }

    #[test]
    fn recorded_transfers_pass_when_every_buffer_is_alive() {
        let records = [
            copy_of(recorded(1, GEN), recorded(2, GEN)),
            TransferRecord::Clear {
                buffer: recorded(3, GEN),
                offset: 0,
                size: 4,
            },
        ];
        let alive = |id: u64| (1..=3).contains(&id).then_some(GEN);
        assert!(check_recorded_transfers(&records, alive, GEN).is_ok());
    }

    #[test]
    fn recorded_transfers_reject_a_freed_or_stale_buffer_in_each_position() {
        let alive = |id: u64| (1..=3).contains(&id).then_some(GEN);
        let freed_src = [copy_of(recorded(9, GEN), recorded(2, GEN))];
        let freed_dst = [copy_of(recorded(1, GEN), recorded(9, GEN))];
        let freed_clear = [TransferRecord::Clear {
            buffer: recorded(9, GEN),
            offset: 0,
            size: 4,
        }];
        for records in [&freed_src[..], &freed_dst[..], &freed_clear[..]] {
            assert_invalid(
                check_recorded_transfers(records, alive, GEN),
                "freed before submit",
            );
        }
        // 表の項目の世代が記録の世代と違う。
        let reissued = |id: u64| (1..=3).contains(&id).then_some(GEN + 1);
        let live = [copy_of(recorded(1, GEN), recorded(2, GEN))];
        assert_invalid(
            check_recorded_transfers(&live, reissued, GEN),
            "freed before submit",
        );
        // 記録の世代が今の世代と違う。
        assert_invalid(
            check_recorded_transfers(&live, alive, GEN + 1),
            "freed before submit",
        );
    }
}
#[cfg(test)]
mod usage_role_check_tests {
    //! `upload`・`download_*` の用途・使用中・範囲の照らしの固定（device に触らない。どの OS でも流れる）。
    //!
    //! 確かめるのは純粋な関数 `usage_access_range`。MEM-109。
    use super::*;

    const LEN: u64 = 16;

    const ROLES: [(&str, UsageRole, &str); 2] = [
        ("upload", UsageRole::UploadDestination, "UPLOAD"),
        ("download_blocking", UsageRole::ReadbackSource, "DOWNLOAD"),
    ];

    /// 読み書きに足りる用途。
    fn full_usage() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    fn invalid(r: Result<(usize, usize), ContractError>) -> String {
        match r {
            Err(ContractError::InvalidArgument(msg)) => msg,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    #[test]
    fn a_usage_without_the_required_value_is_rejected_with_op_and_value_names() {
        for (op, role, name) in ROLES {
            let msg = invalid(usage_access_range(
                op,
                role,
                BufferUsage::STORAGE,
                || false,
                0,
                4,
                LEN,
            ));
            assert!(msg.contains(op), "{msg}");
            assert!(msg.contains(name), "{msg}");
        }
    }

    #[test]
    fn an_empty_usage_is_rejected_even_for_zero_length() {
        for (op, role, _) in ROLES {
            invalid(usage_access_range(
                op,
                role,
                BufferUsage::empty(),
                || false,
                0,
                0,
                LEN,
            ));
        }
    }

    #[test]
    fn the_full_usage_passes_both_roles() {
        for (op, role, _) in ROLES {
            assert!(usage_access_range(op, role, full_usage(), || false, 0, LEN, LEN).is_ok());
        }
    }

    #[test]
    fn a_usage_rejection_wins_over_a_range_rejection() {
        for (op, role, name) in ROLES {
            let msg = invalid(usage_access_range(
                op,
                role,
                BufferUsage::STORAGE,
                || false,
                8,
                16,
                LEN,
            ));
            assert!(msg.contains(name), "{msg}");
        }
    }

    #[test]
    fn a_usage_rejection_wins_over_an_in_use_rejection() {
        for (op, role, name) in ROLES {
            let msg = invalid(usage_access_range(
                op,
                role,
                BufferUsage::STORAGE,
                || true,
                0,
                4,
                LEN,
            ));
            assert!(msg.contains(name), "{msg}");
            assert!(!msg.contains("in use"), "{msg}");
        }
    }

    #[test]
    fn in_use_is_rejected_when_the_usage_passes() {
        for (op, role, _) in ROLES {
            let msg = invalid(usage_access_range(
                op,
                role,
                full_usage(),
                || true,
                0,
                4,
                LEN,
            ));
            assert!(
                msg.contains("buffer is in use by an unfinished submission"),
                "{msg}"
            );
        }
    }

    #[test]
    fn an_out_of_range_input_is_rejected_by_the_range_check() {
        for (op, role, _) in ROLES {
            let got = usage_access_range(op, role, full_usage(), || false, 8, 16, LEN);
            let want = host_range(8, 16, LEN);
            assert!(matches!(got, Err(ContractError::InvalidArgument(_))));
            assert_eq!(format!("{got:?}"), format!("{want:?}"));
        }
    }

    #[test]
    fn a_passing_input_returns_the_host_range() {
        for (op, role, _) in ROLES {
            for (offset, len) in [(0, 16), (8, 8), (16, 0)] {
                assert_eq!(
                    usage_access_range(op, role, full_usage(), || false, offset, len, LEN).unwrap(),
                    host_range(offset, len, LEN).unwrap()
                );
            }
        }
    }
}

#[cfg(test)]
mod usage_reject_without_probe_tests {
    //! 用途で拒む入力では、使用中の判定（投入の完了状態の問い合わせに届くもの）を呼ばないことの固定
    //! （device に触らない。どの OS でも流れる）。確かめるのは純粋な関数 `usage_access_range`。
    use super::*;
    use std::cell::Cell;

    const LEN: u64 = 16;

    const ROLES: [(&str, UsageRole); 2] = [
        ("upload", UsageRole::UploadDestination),
        ("download_blocking", UsageRole::ReadbackSource),
    ];

    #[test]
    fn a_usage_rejection_does_not_call_the_in_use_probe() {
        for (op, role) in ROLES {
            let calls = Cell::new(0_u32);
            let result = usage_access_range(
                op,
                role,
                BufferUsage::STORAGE,
                || {
                    calls.set(calls.get() + 1);
                    false
                },
                0,
                4,
                LEN,
            );
            assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
            assert_eq!(calls.get(), 0, "{op}");
        }
    }

    #[test]
    fn the_in_use_probe_is_called_once_when_the_usage_passes() {
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        for (op, role) in ROLES {
            let calls = Cell::new(0_u32);
            let result = usage_access_range(
                op,
                role,
                usage,
                || {
                    calls.set(calls.get() + 1);
                    true
                },
                0,
                4,
                LEN,
            );
            assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
            assert_eq!(calls.get(), 1, "{op}");
        }
    }
}

#[cfg(all(test, feature = "fault-injection"))]
mod lost_state_tests {
    //! 模擬のロストの状態 `LostState` の固定（device に触らない。どの OS でも流れる。TASK-2932）。
    use super::*;
    use std::sync::Arc;

    type Seen = Arc<Mutex<Vec<DeviceLostReason>>>;

    fn recorder(seen: &Seen) -> LostCallback {
        let seen = Arc::clone(seen);
        Box::new(move |reason| seen.lock().unwrap().push(reason))
    }

    fn all_reasons() -> [DeviceLostReason; 4] {
        [
            DeviceLostReason::Destroyed,
            DeviceLostReason::Unknown,
            DeviceLostReason::ValidationError("v".into()),
            DeviceLostReason::Unrecoverable("u".into()),
        ]
    }

    #[test]
    fn the_callback_runs_once_and_a_second_lose_is_ignored() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(5));
        let seen = Seen::default();
        state.set_callback(recorder(&seen));
        assert!(!state.is_lost());

        assert_eq!(
            state.lose(DeviceLostReason::Unknown, &generation, &source),
            Ok(true)
        );
        assert_eq!(
            state.lose(DeviceLostReason::Destroyed, &generation, &source),
            Ok(false)
        );
        assert!(state.is_lost());
        assert_eq!(*seen.lock().unwrap(), [DeviceLostReason::Unknown]);
    }

    #[test]
    fn every_reason_is_passed_through_unchanged() {
        for reason in all_reasons() {
            let state = LostState::default();
            let (generation, source) = (AtomicU64::new(1), AtomicU64::new(2));
            let seen = Seen::default();
            state.set_callback(recorder(&seen));
            state.lose(reason.clone(), &generation, &source).unwrap();
            assert_eq!(*seen.lock().unwrap(), [reason]);
        }
    }

    #[test]
    fn the_generation_is_taken_once() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(7));
        state
            .lose(DeviceLostReason::Unknown, &generation, &source)
            .unwrap();
        assert_eq!(generation.load(Ordering::Relaxed), 7);
        assert_eq!(source.load(Ordering::Relaxed), 8);
        state
            .lose(DeviceLostReason::Destroyed, &generation, &source)
            .unwrap();
        assert_eq!(generation.load(Ordering::Relaxed), 7);
        assert_eq!(source.load(Ordering::Relaxed), 8);
    }

    #[test]
    fn an_exhausted_source_leaves_the_state_unchanged() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(u64::MAX));
        let seen = Seen::default();
        state.set_callback(recorder(&seen));
        assert_eq!(
            state.lose(DeviceLostReason::Unknown, &generation, &source),
            Err(GenerationExhausted)
        );
        assert!(!state.is_lost());
        assert_eq!(generation.load(Ordering::Relaxed), 1);
        assert_eq!(source.load(Ordering::Relaxed), u64::MAX);
        assert!(seen.lock().unwrap().is_empty());

        // 源が戻れば、保持されたままのコールバックでロストできる。
        source.store(3, Ordering::Relaxed);
        state
            .lose(DeviceLostReason::Destroyed, &generation, &source)
            .unwrap();
        assert_eq!(*seen.lock().unwrap(), [DeviceLostReason::Destroyed]);
        assert_eq!(generation.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn a_callback_registered_after_the_loss_is_kept_but_not_called() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(2));
        state
            .lose(DeviceLostReason::Unknown, &generation, &source)
            .unwrap();
        let seen = Seen::default();
        state.set_callback(recorder(&seen));
        state
            .lose(DeviceLostReason::Destroyed, &generation, &source)
            .unwrap();
        assert!(seen.lock().unwrap().is_empty());
        assert!(state.lock().callback.is_some());
    }

    #[test]
    fn a_loss_without_a_callback_then_a_registration_never_calls_it() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(2));
        state
            .lose(DeviceLostReason::Unknown, &generation, &source)
            .unwrap();
        let seen = Seen::default();
        state.set_callback(recorder(&seen));
        state
            .lose(DeviceLostReason::Destroyed, &generation, &source)
            .unwrap();
        assert!(seen.lock().unwrap().is_empty());
    }

    /// 捨てられるときに、同じ状態の `set_callback` と `lose` を呼ぶ値。
    struct ReentrantDrop {
        state: Arc<LostState>,
        generation: Arc<AtomicU64>,
        source: Arc<AtomicU64>,
        done: Arc<Mutex<bool>>,
    }

    impl Drop for ReentrantDrop {
        fn drop(&mut self) {
            self.state.set_callback(Box::new(|_| {}));
            let _ = self
                .state
                .lose(DeviceLostReason::Unknown, &self.generation, &self.source);
            *self.done.lock().unwrap() = true;
        }
    }

    #[test]
    fn dropping_an_overwritten_callback_may_reenter_without_deadlock() {
        let state = Arc::new(LostState::default());
        let generation = Arc::new(AtomicU64::new(1));
        let source = Arc::new(AtomicU64::new(2));
        let done = Arc::new(Mutex::new(false));
        let guard = ReentrantDrop {
            state: Arc::clone(&state),
            generation: Arc::clone(&generation),
            source: Arc::clone(&source),
            done: Arc::clone(&done),
        };
        state.set_callback(Box::new(move |_| {
            let _keep = &guard;
        }));
        // 上書きで古いコールバックが捨てられ、その `Drop` が再入する。錠を握ったままなら詰まる。
        state.set_callback(Box::new(|_| {}));
        assert!(*done.lock().unwrap());
        assert!(state.is_lost());
    }

    #[test]
    fn concurrent_loses_call_the_callback_once_and_advance_the_source_once() {
        const THREADS: usize = 8;
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(10));
        let seen = Seen::default();
        state.set_callback(recorder(&seen));
        let barrier = std::sync::Barrier::new(THREADS);
        std::thread::scope(|scope| {
            for _ in 0..THREADS {
                scope.spawn(|| {
                    barrier.wait();
                    state
                        .lose(DeviceLostReason::Unknown, &generation, &source)
                        .unwrap();
                });
            }
        });
        assert_eq!(seen.lock().unwrap().len(), 1);
        assert_eq!(source.load(Ordering::Relaxed), 11);
        assert_eq!(generation.load(Ordering::Relaxed), 10);
    }

    #[test]
    fn a_later_registration_replaces_the_earlier_one() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(2));
        let (first, second) = (Seen::default(), Seen::default());
        state.set_callback(recorder(&first));
        state.set_callback(recorder(&second));
        state
            .lose(DeviceLostReason::Unknown, &generation, &source)
            .unwrap();
        assert!(first.lock().unwrap().is_empty());
        assert_eq!(second.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_callback_runs_outside_the_lock() {
        let state = Arc::new(LostState::default());
        let (generation, source) = (Arc::new(AtomicU64::new(1)), Arc::new(AtomicU64::new(2)));
        let reentered = Arc::new(Mutex::new(None));
        {
            let (state2, generation2, source2, reentered) = (
                Arc::clone(&state),
                Arc::clone(&generation),
                Arc::clone(&source),
                Arc::clone(&reentered),
            );
            state.set_callback(Box::new(move |_| {
                // 錠を持ったまま呼ばれていれば、ここで詰まる。
                state2.set_callback(Box::new(|_| {}));
                let again = state2.lose(DeviceLostReason::Unknown, &generation2, &source2);
                *reentered.lock().unwrap() = Some((state2.is_lost(), again));
            }));
        }
        state
            .lose(DeviceLostReason::Destroyed, &generation, &source)
            .unwrap();
        assert_eq!(*reentered.lock().unwrap(), Some((true, Ok(false))));
    }

    #[test]
    fn a_poisoned_lock_does_not_panic() {
        let state = Arc::new(LostState::default());
        let poisoner = Arc::clone(&state);
        let _ = std::thread::spawn(move || {
            let _guard = poisoner.inner.lock().unwrap();
            panic!("poison the lock");
        })
        .join();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(2));
        let seen = Seen::default();
        state.set_callback(recorder(&seen));
        state
            .lose(DeviceLostReason::Unknown, &generation, &source)
            .unwrap();
        assert_eq!(seen.lock().unwrap().len(), 1);
    }
}

#[cfg(all(test, feature = "fault-injection"))]
mod gate_tests {
    //! 試験用の門の値の状態 `GateValues` の固定（device に触らない。どの OS でも流れる。TASK-319）。
    use super::*;

    fn issued(values: &mut GateValues) -> u64 {
        values.arm();
        let value = values.next_wait().expect("next_wait").expect("armed");
        values.issue(value);
        value
    }

    /// 仕込みの無いときは積む値が無く、仕込むと積んだ最大の値の次の値になる。2 回仕込んでも同じ値。
    #[test]
    fn arming_gives_the_next_wait_value() {
        let mut values = GateValues::default();
        assert_eq!(values.next_wait(), Ok(None));
        values.arm();
        assert_eq!(values.next_wait(), Ok(Some(1)));
        values.arm();
        assert_eq!(values.next_wait(), Ok(Some(1)));
    }

    /// `next_wait` は仕込みを外さない。確定しなかった投入の後も、次の投入が同じ値で積む。
    #[test]
    fn reading_the_wait_value_keeps_the_arming() {
        let mut values = GateValues::default();
        values.arm();
        assert_eq!(values.next_wait(), Ok(Some(1)));
        assert_eq!(values.next_wait(), Ok(Some(1)));
        assert!(values.armed);
    }

    /// `issue` は仕込みを外し、次の仕込みは 1 つ大きい値で積む。
    #[test]
    fn issuing_consumes_the_arming() {
        let mut values = GateValues::default();
        assert_eq!(issued(&mut values), 1);
        assert_eq!(values.next_wait(), Ok(None));
        assert_eq!(issued(&mut values), 2);
    }

    /// `open_all` は仕込みを外し、積んだ最大の値まで開ける。2 回目は何も開けない。
    #[test]
    fn opening_all_raises_to_the_highest_issued_value_once() {
        let mut values = GateValues::default();
        issued(&mut values);
        issued(&mut values);
        values.arm();
        assert_eq!(values.open_all(), Some(2));
        assert_eq!(values.next_wait(), Ok(None));
        assert_eq!(values.open_all(), None);
    }

    /// 積んだ門が無いときの `open_all` は何も開けず、仕込みだけを外す。
    #[test]
    fn opening_without_an_issued_gate_only_disarms() {
        let mut values = GateValues::default();
        values.arm();
        assert_eq!(values.open_all(), None);
        assert_eq!(values.next_wait(), Ok(None));
    }

    /// 上限の過ぎた門はその値まで開け、開けた値を下げない。
    #[test]
    fn expiry_opens_up_to_its_value_and_never_lowers() {
        let mut values = GateValues::default();
        issued(&mut values);
        issued(&mut values);
        assert_eq!(values.expire(1), Some(1));
        assert_eq!(values.expire(1), None);
        assert_eq!(values.open_all(), Some(2));
        assert_eq!(values.expire(2), None);
        assert_eq!(values.expire(1), None);
        assert_eq!(values.opened, 2);
    }

    /// 値が尽きていたら `Err` を返し、状態を変えない。
    #[test]
    fn an_exhausted_value_is_an_error_and_keeps_the_state() {
        let values = GateValues {
            armed: true,
            issued: u64::MAX,
            opened: 0,
        };
        let before = values;
        assert_eq!(values.next_wait(), Err(GateValueExhausted));
        assert_eq!(values, before);
    }

    /// 門の待ちの上限は 500 ms。
    #[test]
    fn the_gate_expiry_is_500_ms() {
        assert_eq!(GATE_EXPIRY, std::time::Duration::from_millis(500));
    }
}

#[cfg(test)]
mod dispatch_checked_tests {
    use super::*;
    use fandhe_silicon_core::execution::DType;
    use std::cell::{Cell, RefCell};

    fn spec<'a>(slot: u32, dtype: DType, shape: &'a [u64]) -> OperandSpec<'a> {
        OperandSpec {
            slot,
            dtype,
            shape,
            stride: &[],
            alignment: 0,
        }
    }

    fn binding(slot: u32) -> OperandBinding {
        OperandBinding { slot, offset: 0 }
    }

    fn starts_with(r: Result<(), ContractError>, prefix: &str) -> bool {
        matches!(r, Err(ContractError::InvalidArgument(m)) if m.starts_with(prefix))
    }

    #[test]
    fn handle_record_returns_the_length_when_generation_and_size_match() {
        assert_eq!(check_handle_record(3, 16, 3, 16), Ok(16));
    }

    #[test]
    fn handle_record_rejects_a_different_generation() {
        assert!(matches!(
            check_handle_record(2, 16, 3, 16),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn handle_record_rejects_a_larger_size() {
        assert!(matches!(
            check_handle_record(3, 400, 3, 16),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    #[test]
    fn handle_record_rejects_a_smaller_size() {
        assert!(matches!(
            check_handle_record(3, 4, 3, 16),
            Err(ContractError::InvalidArgument(_))
        ));
    }

    /// BIND-50: 長さ 0 の次元は、束縛を表で引く前に C8 で拒む。
    #[test]
    fn zero_length_dimension_is_rejected_before_any_lookup() {
        let shape_a = [0u64, 4];
        let shape_b = [4u64, 4];
        let shape_c = [0u64, 4];
        let declared = [
            spec(0, DType::F32, &shape_a),
            spec(1, DType::F32, &shape_b),
            spec(2, DType::F32, &shape_c),
        ];
        let bindings = [binding(0), binding(1), binding(2)];
        let calls = Cell::new(0u32);
        let result = check_declared_operands(
            &declared,
            &bindings,
            &[],
            |_| {
                calls.set(calls.get() + 1);
                Err(ContractError::DeviceMismatch)
            },
            1 << 20,
        );
        assert!(starts_with(result, "C8:"));
        assert_eq!(calls.get(), 0);
    }

    /// BIND-52: 実際の長さを超える宣言は C4 で拒む。
    #[test]
    fn declaration_larger_than_the_buffer_length_is_rejected_by_c4() {
        let shape = [100u64];
        let declared = [spec(0, DType::F32, &shape)];
        let result = check_declared_operands(&declared, &[binding(0)], &[], |_| Ok(16), 1 << 20);
        assert!(starts_with(result, "C4:"));
    }

    /// BIND-61: 上限を 1 バイト超える宣言は C8、上限ちょうどは通る。
    #[test]
    fn declaration_one_byte_over_the_limit_is_rejected_and_the_limit_passes() {
        let limit: u64 = 1 << 20;
        let over = [limit.checked_add(1).unwrap()];
        let exact = [limit];
        let result =
            check_declared_operands(&[spec(0, DType::Bool, &over)], &[], &[], |_| Ok(0), limit);
        assert!(starts_with(result, "C8:"));
        let result =
            check_declared_operands(&[spec(0, DType::Bool, &exact)], &[], &[], |_| Ok(0), limit);
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn lookup_errors_are_returned_as_they_are() {
        let shape = [4u64];
        let declared = [spec(0, DType::F32, &shape)];
        let result = check_declared_operands(
            &declared,
            &[binding(0)],
            &[],
            |_| Err(ContractError::DeviceMismatch),
            1 << 20,
        );
        assert_eq!(result, Err(ContractError::DeviceMismatch));
        let invalid = ContractError::InvalidArgument("lookup".into());
        let result = check_declared_operands(
            &declared,
            &[binding(0)],
            &[],
            |_| Err(invalid.clone()),
            1 << 20,
        );
        assert_eq!(result, Err(invalid));
    }

    #[test]
    fn every_binding_is_looked_up_once_when_the_declaration_passes() {
        let shape = [4u64];
        let declared = [spec(0, DType::F32, &shape), spec(1, DType::F32, &shape)];
        let calls = Cell::new(0u32);
        let result = check_declared_operands(
            &declared,
            &[binding(0), binding(1)],
            &[],
            |_| {
                calls.set(calls.get() + 1);
                Ok(16)
            },
            1 << 20,
        );
        assert_eq!(result, Ok(()));
        assert_eq!(calls.get(), 2);
    }

    fn aligned_spec<'a>(
        slot: u32,
        dtype: DType,
        shape: &'a [u64],
        alignment: u32,
    ) -> OperandSpec<'a> {
        OperandSpec {
            slot,
            dtype,
            shape,
            stride: &[],
            alignment,
        }
    }

    fn binding_at(slot: u32, offset: u64) -> OperandBinding {
        OperandBinding { slot, offset }
    }

    /// 容量の問い合わせで受けた位置を記録しながら、位置ごとの結果を返す。
    fn run(
        declared: &[OperandSpec<'_>],
        bindings: &[OperandBinding],
        consts: &[OperandConstant<'_>],
        limit: u64,
        answer: impl Fn(usize) -> Result<u64, ContractError>,
    ) -> (Result<(), ContractError>, Vec<usize>) {
        let seen: RefCell<Vec<usize>> = RefCell::new(Vec::new());
        let result = check_declared_operands(
            declared,
            bindings,
            consts,
            |pos| {
                seen.borrow_mut().push(pos);
                answer(pos)
            },
            limit,
        );
        (result, seen.into_inner())
    }

    #[test]
    fn misaligned_offset_is_rejected_by_c5_after_every_binding_is_looked_up() {
        let shape = [4u64];
        let declared = [
            aligned_spec(0, DType::F32, &shape, 0),
            aligned_spec(1, DType::F32, &shape, 16),
        ];
        let bindings = [binding_at(0, 0), binding_at(1, 4)];
        let (result, seen) = run(&declared, &bindings, &[], 1 << 20, |_| Ok(64));
        assert!(starts_with(result, "C5:"));
        assert_eq!(seen, vec![0, 1]);
    }

    #[test]
    fn constant_size_mismatch_is_rejected_by_c6() {
        let shape = [4u64];
        let shape_u32 = [3u64];
        let declared = [
            spec(0, DType::F32, &shape),
            spec(1, DType::F32, &shape),
            spec(2, DType::U32, &shape_u32),
        ];
        let bindings = [binding_at(0, 0), binding_at(1, 0)];
        let consts = [OperandConstant {
            slot: 2,
            bytes: &[0u8; 8],
        }];
        let (result, seen) = run(&declared, &bindings, &consts, 1 << 20, |_| Ok(16));
        assert!(starts_with(result, "C6:"));
        assert_eq!(seen, vec![0, 1]);
    }

    #[test]
    fn slot_mistakes_are_rejected_by_c7_without_any_lookup() {
        let shape = [4u64];
        let shape_one = [1u64];
        let four = [0u8; 4];
        let nine = [OperandConstant {
            slot: 9,
            bytes: &four,
        }];
        let same = [OperandConstant {
            slot: 0,
            bytes: &four,
        }];
        let one = [spec(0, DType::F32, &shape)];
        let one_u32 = [spec(0, DType::U32, &shape_one)];
        let cases: [(
            &[OperandSpec<'_>],
            Vec<OperandBinding>,
            &[OperandConstant<'_>],
        ); 4] = [
            (&one, vec![binding_at(0, 0), binding_at(5, 0)], &[]),
            (&one, vec![binding_at(0, 0), binding_at(0, 0)], &[]),
            (&one, vec![binding_at(0, 0)], &nine),
            (&one_u32, vec![binding_at(0, 0)], &same),
        ];
        for (declared, bindings, consts) in cases {
            let (result, seen) = run(declared, &bindings, consts, 1 << 20, |_| {
                Err(ContractError::DeviceMismatch)
            });
            assert!(starts_with(result, "C7:"));
            assert!(seen.is_empty());
        }
    }

    #[test]
    fn overflowing_declaration_is_rejected_by_c8_without_any_lookup() {
        let shape = [u64::MAX];
        let declared = [spec(0, DType::F32, &shape)];
        let (result, seen) = run(&declared, &[binding_at(0, 0)], &[], 1 << 20, |_| {
            Err(ContractError::DeviceMismatch)
        });
        assert!(starts_with(result, "C8:"));
        assert!(seen.is_empty());
    }

    #[test]
    fn c8_comes_before_a_lookup_error() {
        let zero = [0u64, 4];
        let shape = [4u64];
        let declared = [spec(0, DType::F32, &shape), spec(1, DType::F32, &zero)];
        let bindings = [binding_at(0, 0), binding_at(1, 0)];
        let (result, seen) = run(&declared, &bindings, &[], 1 << 20, |_| {
            Err(ContractError::InvalidArgument("lookup".into()))
        });
        assert!(starts_with(result, "C8:"));
        assert!(seen.is_empty());
    }

    #[test]
    fn c7_comes_before_a_lookup_error() {
        let shape = [4u64];
        let declared = [spec(0, DType::F32, &shape)];
        let bindings = [binding_at(0, 0), binding_at(5, 0)];
        let (result, seen) = run(&declared, &bindings, &[], 1 << 20, |_| {
            Err(ContractError::InvalidArgument("lookup".into()))
        });
        assert!(starts_with(result, "C7:"));
        assert!(seen.is_empty());
    }

    #[test]
    fn c4_stops_the_lookups_at_the_first_violation() {
        let shape = [100u64];
        let declared = [spec(0, DType::F32, &shape), spec(1, DType::F32, &shape)];
        let bindings = [binding_at(0, 0), binding_at(1, 0)];
        let (result, seen) = run(&declared, &bindings, &[], 1 << 20, |pos| {
            if pos == 0 {
                Ok(16)
            } else {
                Err(ContractError::DeviceMismatch)
            }
        });
        assert!(matches!(
            &result,
            Err(ContractError::InvalidArgument(m)) if m.starts_with("C4:") && m.contains("slot 0")
        ));
        assert_eq!(seen, vec![0]);
    }

    #[test]
    fn the_first_lookup_error_wins_over_a_later_c4() {
        let shape = [100u64];
        let declared = [spec(0, DType::F32, &shape), spec(1, DType::F32, &shape)];
        let bindings = [binding_at(0, 0), binding_at(1, 0)];
        let invalid = ContractError::InvalidArgument("lookup".into());
        let (result, _) = run(&declared, &bindings, &[], 1 << 20, |pos| {
            if pos == 0 {
                Err(ContractError::InvalidArgument("lookup".into()))
            } else {
                Ok(16)
            }
        });
        assert_eq!(result, Err(invalid));
    }

    #[test]
    fn a_lookup_error_wins_over_c5() {
        let shape = [4u64];
        let declared = [aligned_spec(0, DType::F32, &shape, 16)];
        let (result, _) = run(&declared, &[binding_at(0, 4)], &[], 1 << 20, |_| {
            Err(ContractError::DeviceMismatch)
        });
        assert_eq!(result, Err(ContractError::DeviceMismatch));
    }

    #[test]
    fn offset_counts_against_the_capacity() {
        let shape = [4u64];
        let declared = [spec(0, DType::F32, &shape)];
        let (result, _) = run(&declared, &[binding_at(0, 16)], &[], 1 << 20, |_| Ok(32));
        assert_eq!(result, Ok(()));
        let (result, _) = run(&declared, &[binding_at(0, 20)], &[], 1 << 20, |_| Ok(32));
        assert!(starts_with(result, "C4:"));
    }

    #[test]
    fn lookups_follow_the_binding_order_not_the_slot_order() {
        let shape = [4u64];
        let declared = [spec(1, DType::F32, &shape), spec(3, DType::F32, &shape)];
        let bindings = [binding_at(3, 0), binding_at(1, 0)];
        let (result, seen) = run(&declared, &bindings, &[], 1 << 20, |_| Ok(16));
        assert_eq!(result, Ok(()));
        assert_eq!(seen, vec![0, 1]);
    }

    #[test]
    fn extreme_values_return_a_result_without_panicking() {
        let big = [u64::MAX];
        let declared = [spec(0, DType::Bool, &big)];
        let (result, _) = run(&declared, &[binding_at(0, 0)], &[], u64::MAX, |_| {
            Ok(u64::MAX)
        });
        assert_eq!(result, Ok(()));
        let (result, _) = run(&declared, &[binding_at(0, u64::MAX)], &[], u64::MAX, |_| {
            Ok(u64::MAX)
        });
        assert!(starts_with(result, "C4:"));
        let declared = [spec(0, DType::F32, &big)];
        let (result, _) = run(&declared, &[binding_at(0, 0)], &[], u64::MAX, |_| {
            Ok(u64::MAX)
        });
        assert!(starts_with(result, "C8:"));
    }
}

#[cfg(test)]
mod reflection_value_tests {
    use super::*;

    /// ART-89: `DType` の 5 通りが reflection の型に写る。
    #[test]
    fn expected_data_type_maps_five_dtypes() {
        assert_eq!(
            expected_data_type(DType::F32),
            Some(ReflectedDataType::Float)
        );
        assert_eq!(
            expected_data_type(DType::F16),
            Some(ReflectedDataType::Half)
        );
        assert_eq!(
            expected_data_type(DType::U32),
            Some(ReflectedDataType::UInt)
        );
        assert_eq!(expected_data_type(DType::I32), Some(ReflectedDataType::Int));
        assert_eq!(
            expected_data_type(DType::Bool),
            Some(ReflectedDataType::Bool)
        );
    }

    /// 対応表の値と要素のバイト数の組を並べ、`Struct` と `Other` はどの `DType` にも当たらない。
    #[test]
    fn mapped_types_pair_with_byte_size_and_exclude_struct_other() {
        let table = [
            (DType::F32, ReflectedDataType::Float, 4),
            (DType::F16, ReflectedDataType::Half, 2),
            (DType::U32, ReflectedDataType::UInt, 4),
            (DType::I32, ReflectedDataType::Int, 4),
            (DType::Bool, ReflectedDataType::Bool, 1),
        ];
        for (dtype, expected, bytes) in table {
            assert_eq!(expected_data_type(dtype), Some(expected));
            assert_eq!(dtype.byte_size(), bytes);
            assert_ne!(expected, ReflectedDataType::Struct);
            assert_ne!(expected, ReflectedDataType::Other(0));
        }
    }

    /// バイト長 4 と `Float` は `Bytes(4)`・`Float` で、slot は index と同じ。
    #[test]
    fn classify_keeps_slot_size_and_type() {
        let got = classify_reflected_buffer(3, 4, ReflectedDataType::Float);
        assert_eq!(
            got,
            Ok(ReflectedBuffer {
                slot: 3,
                size: ReflectedSize::Bytes(4),
                data_type: ReflectedDataType::Float,
            })
        );
    }

    /// バイト長 0 は `Unchecked` で、型はそのまま。
    #[test]
    fn classify_zero_size_is_unchecked() {
        let got = classify_reflected_buffer(0, 0, ReflectedDataType::Half);
        assert_eq!(
            got,
            Ok(ReflectedBuffer {
                slot: 0,
                size: ReflectedSize::Unchecked,
                data_type: ReflectedDataType::Half,
            })
        );
    }

    /// `Struct` は型のまま持ち、バイト長 12 は `Bytes(12)`。
    #[test]
    fn classify_struct_keeps_size() {
        let got = classify_reflected_buffer(1, 12, ReflectedDataType::Struct);
        assert_eq!(
            got,
            Ok(ReflectedBuffer {
                slot: 1,
                size: ReflectedSize::Bytes(12),
                data_type: ReflectedDataType::Struct,
            })
        );
    }

    /// 対応表の外の型は `Other` の値のまま持つ。
    #[test]
    fn classify_other_type_is_kept() {
        let got = classify_reflected_buffer(2, 8, ReflectedDataType::Other(7));
        assert_eq!(got.map(|b| b.data_type), Ok(ReflectedDataType::Other(7)));
    }

    /// index が `u32` に収まらないと `BackendFailure`。
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn classify_index_over_u32_fails() {
        let over = usize::try_from(u64::from(u32::MAX) + 1).unwrap_or(usize::MAX);
        let got = classify_reflected_buffer(over, 4, ReflectedDataType::Float);
        assert!(matches!(
            got,
            Err(ContractError::BackendFailure {
                op: "create_pipeline",
                backend: BackendKind::Metal,
                ..
            })
        ));
    }

    /// index が `u32::MAX` ちょうどなら通る。
    #[test]
    fn classify_index_u32_max_passes() {
        let max = usize::try_from(u32::MAX).unwrap_or(usize::MAX);
        let got = classify_reflected_buffer(max, 4, ReflectedDataType::Int);
        assert_eq!(got.map(|b| b.slot), Ok(u32::MAX));
    }

    /// `classify_reflected_buffer` の結果で `PipelineReflection` を組み、両方の欄を読める。
    #[test]
    fn pipeline_reflection_holds_count_and_buffers() {
        let buffers: Vec<ReflectedBuffer> = [
            classify_reflected_buffer(0, 4, ReflectedDataType::Float),
            classify_reflected_buffer(2, 0, ReflectedDataType::Struct),
        ]
        .into_iter()
        .filter_map(Result::ok)
        .collect();
        let reflection = PipelineReflection {
            argument_count: 3,
            buffers: buffers.clone(),
        };
        assert_eq!(reflection.argument_count, 3);
        assert_eq!(reflection.buffers, buffers);
        assert_eq!(reflection.buffers.len(), 2);
    }
}

#[cfg(all(test, feature = "artifact-inspection"))]
mod artifact_path_tests {
    use super::*;
    use std::path::{Path, PathBuf};

    /// 試験ごとの一時ディレクトリ。落ちたときも `Drop` で消す。
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "fandhe-silicon-artifact-path-{}-{name}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn is_invalid(r: Result<&str, ContractError>) -> bool {
        matches!(r, Err(ContractError::InvalidArgument(_)))
    }

    fn is_rejected(r: Result<Vec<u8>, ContractError>) -> bool {
        matches!(
            r,
            Err(ContractError::ArtifactRejected {
                kind: "binary-archive",
                ..
            })
        )
    }

    #[test]
    fn path_str_accepts_absolute_utf8() {
        let p = Path::new("/tmp/fandhe-silicon-artifact.bin");
        assert_eq!(
            artifact_path_str(p).unwrap(),
            "/tmp/fandhe-silicon-artifact.bin"
        );
    }

    #[test]
    fn path_str_rejects_relative_and_empty() {
        assert!(is_invalid(artifact_path_str(Path::new(
            "relative/archive.bin"
        ))));
        assert!(is_invalid(artifact_path_str(Path::new(""))));
    }

    #[cfg(unix)]
    #[test]
    fn path_str_rejects_non_utf8() {
        use std::os::unix::ffi::OsStrExt as _;
        let p = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/\xff"));
        assert!(is_invalid(artifact_path_str(p)));
    }

    #[test]
    fn read_returns_bytes_with_default_limit() {
        assert_eq!(ARTIFACT_READ_LIMIT, 1 << 28);
        let dir = TempDir::new("read-ok");
        let path = dir.0.join("a.bin");
        std::fs::write(&path, [1u8, 2, 3]).unwrap();
        assert_eq!(
            read_written_artifact(&path, ARTIFACT_READ_LIMIT).unwrap(),
            vec![1, 2, 3]
        );
    }

    #[test]
    fn read_enforces_limit_boundary() {
        let dir = TempDir::new("read-limit");
        let path = dir.0.join("a.bin");
        std::fs::write(&path, [1u8, 2, 3, 4]).unwrap();
        assert_eq!(read_written_artifact(&path, 4).unwrap().len(), 4);
        assert!(is_rejected(read_written_artifact(&path, 3)));
    }

    #[test]
    fn read_rejects_empty_missing_and_directory() {
        let dir = TempDir::new("read-bad");
        let empty = dir.0.join("empty.bin");
        std::fs::write(&empty, []).unwrap();
        assert!(is_rejected(read_written_artifact(
            &empty,
            ARTIFACT_READ_LIMIT
        )));
        let missing = dir.0.join("missing.bin");
        assert!(is_rejected(read_written_artifact(
            &missing,
            ARTIFACT_READ_LIMIT
        )));
        let sub = dir.0.join("sub");
        std::fs::create_dir(&sub).unwrap();
        assert!(is_rejected(read_written_artifact(
            &sub,
            ARTIFACT_READ_LIMIT
        )));
    }

    #[cfg(all(unix, any(target_os = "linux", target_os = "macos")))]
    #[test]
    fn read_open_does_not_follow_symlink() {
        // 検査後に通常のファイルがリンクへ差し替わった場合を、open だけで拒否することを確かめる。
        use std::os::unix::fs::OpenOptionsExt as _;
        let dir = TempDir::new("read-nofollow");
        let target = dir.0.join("target.bin");
        std::fs::write(&target, [1u8]).unwrap();
        let link = dir.0.join("link.bin");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(target_os = "macos")]
        options.custom_flags(0x4 | 0x100);
        #[cfg(all(target_os = "linux", any(target_arch = "arm", target_arch = "aarch64")))]
        options.custom_flags(0o4000 | 0o100_000);
        #[cfg(all(
            target_os = "linux",
            not(any(target_arch = "arm", target_arch = "aarch64"))
        ))]
        options.custom_flags(0o4000 | 0o400_000);
        assert!(options.open(&link).is_err());
        assert!(options.open(&target).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn read_rejects_symlink() {
        let dir = TempDir::new("read-link");
        let target = dir.0.join("target.bin");
        std::fs::write(&target, [1u8, 2, 3]).unwrap();
        let link = dir.0.join("link.bin");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(is_rejected(read_written_artifact(
            &link,
            ARTIFACT_READ_LIMIT
        )));
        assert_eq!(
            read_written_artifact(&target, ARTIFACT_READ_LIMIT).unwrap(),
            vec![1, 2, 3]
        );
    }
}

/// 破棄の部品の試験（device に触らない。どの OS でも流れる。TASK-189 のポインタ）。
#[cfg(test)]
mod teardown_tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU8;

    type Fake = Arc<AtomicU8>;

    fn fake_state(group: &Fake) -> GroupState {
        match group.load(Ordering::SeqCst) {
            0 => GroupState::Pending,
            2 => GroupState::Failed,
            _ => GroupState::Completed,
        }
    }

    type Seen = Arc<Mutex<Vec<(u64, CompletionState)>>>;

    fn recorder(seen: &Seen, tag: u64) -> Callback {
        let seen = Arc::clone(seen);
        Box::new(move |state| seen.lock().expect("lock").push((tag, state)))
    }

    fn fake_table(states: &[u8]) -> (Submissions<Fake>, Vec<Fake>) {
        let mut subs = Submissions::new();
        let mut groups = Vec::new();
        for state in states {
            let group: Fake = Arc::new(AtomicU8::new(*state));
            subs.pending.insert(subs.next_sequence, Arc::clone(&group));
            subs.next_sequence += 1;
            groups.push(group);
        }
        (subs, groups)
    }

    /// 待つと完了にする（0 なら 1 にする）。
    fn finish(group: &Fake) {
        let _ = group.compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst);
    }

    #[test]
    fn finish_all_waits_every_group_without_registrations() {
        let (mut subs, groups) = fake_table(&[0, 0, 0]);
        finish_all(
            &mut subs,
            0,
            finish,
            fake_state,
            |callback: Callback, state| callback(state),
        );
        for group in &groups {
            assert_eq!(group.load(Ordering::SeqCst), 1);
        }
    }

    #[test]
    fn finish_all_calls_the_registered_callbacks_with_the_polled_state_after_waiting() {
        let (mut subs, groups) = fake_table(&[0, 0, 0]);
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        subs.callbacks.push((2, 0, recorder(&seen, 2)));
        subs.callbacks.push((3, 0, recorder(&seen, 3)));
        // 2 番の列は待ったあとに失敗になる。
        let wait = |group: &Fake| {
            if Arc::ptr_eq(group, &groups[1]) {
                group.store(2, Ordering::SeqCst);
            } else {
                finish(group);
            }
        };
        finish_all(
            &mut subs,
            0,
            wait,
            fake_state,
            |callback: Callback, state| callback(state),
        );
        for group in &groups {
            assert_ne!(group.load(Ordering::SeqCst), 0);
        }
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![(2, CompletionState::Lost), (3, CompletionState::Complete)]
        );
        assert!(subs.callbacks.is_empty());
    }

    #[test]
    fn discard_all_empties_the_open_encoders_and_a_later_close_is_a_no_op() {
        let open = OpenEncoders::new();
        open.lock().insert(5, Vec::new());
        open.lock().insert(6, Vec::new());
        open.discard_all();
        assert!(open.lock().is_empty());
        __BackendSharedEncoderCloser::close(&open, 5);
        assert!(open.lock().is_empty());
    }

    #[test]
    fn take_all_lost_returns_every_registration_as_lost_and_empties_the_table() {
        let (mut subs, _groups) = fake_table(&[0, 1]);
        subs.callbacks.push((1, 0, Box::new(|_| {})));
        subs.callbacks.push((2, 1, Box::new(|_| {})));
        let taken = subs.take_all_lost();
        assert_eq!(taken.len(), 2);
        assert!(taken.iter().all(|(_, _, s)| *s == CompletionState::Lost));
        assert!(subs.callbacks.is_empty());
    }

    type Payload = Option<Box<dyn std::any::Any + Send>>;

    #[test]
    fn destroy_steps_run_in_order() {
        let log: RefCell<Vec<&str>> = RefCell::new(Vec::new());
        let out = destroy_in_order(
            (),
            |_| {
                log.borrow_mut().push("flush");
                None
            },
            |_| log.borrow_mut().push("wait"),
            |_| {
                log.borrow_mut().push("notify");
                None
            },
            |_| log.borrow_mut().push("release"),
        );
        assert!(out.is_none());
        assert_eq!(*log.borrow(), ["flush", "wait", "notify", "release"]);
    }

    #[test]
    fn destroy_steps_return_the_first_panic_after_release() {
        let released = RefCell::new(false);
        let out: Payload = destroy_in_order(
            (),
            |_| Some(Box::new(1_u8)),
            |_| {},
            |_| Some(Box::new(2_u16)),
            |_| *released.borrow_mut() = true,
        );
        assert!(*released.borrow());
        assert!(out.expect("payload").is::<u8>());
    }

    #[test]
    fn destroy_steps_return_the_notify_panic_when_flush_has_none() {
        let out: Payload =
            destroy_in_order((), |_| None, |_| {}, |_| Some(Box::new(2_u16)), |_| {});
        assert!(out.expect("payload").is::<u16>());
    }
}

#[cfg(test)]
mod cache_key_specialization_tests {
    //! function constant の値だけを変えたキーの固定（device に触らない。どの OS でも流れる）。TASK-502 のポインタ。
    use super::*;

    const SRC: &str = "kernel void k() {}";
    const VERSION: u64 = 0x0123_4567_89ab_cdef;

    /// `MslSpecialized`・`MslSpecializedWithOptions` で、定数の値だけを変えると `specialization_hash` だけが変わる。
    #[test]
    fn changing_only_a_function_constant_value_changes_only_the_specialization_hash() {
        let pairs = [
            (FunctionConstantValue::U32(4), FunctionConstantValue::U32(5)),
            (
                FunctionConstantValue::Bool(true),
                FunctionConstantValue::Bool(false),
            ),
        ];
        for (a, b) in pairs {
            let ca = [FunctionConstant { index: 0, value: a }];
            let cb = [FunctionConstant { index: 0, value: b }];
            let inputs = [
                (
                    PipelineInput::MslSpecialized {
                        source: SRC,
                        entry_point: "k",
                        function_constants: &ca,
                    },
                    PipelineInput::MslSpecialized {
                        source: SRC,
                        entry_point: "k",
                        function_constants: &cb,
                    },
                ),
                (
                    PipelineInput::MslSpecializedWithOptions {
                        source: SRC,
                        entry_point: "k",
                        function_constants: &ca,
                        math_mode: MslMathMode::Safe,
                        float_functions: MslFloatFunctions::Precise,
                    },
                    PipelineInput::MslSpecializedWithOptions {
                        source: SRC,
                        entry_point: "k",
                        function_constants: &cb,
                        math_mode: MslMathMode::Safe,
                        float_functions: MslFloatFunctions::Precise,
                    },
                ),
            ];
            for (x, y) in &inputs {
                let kx = metal_cache_key(x, false, VERSION).expect("x");
                let ky = metal_cache_key(y, false, VERSION).expect("y");
                assert_ne!(kx.specialization_hash, ky.specialization_hash, "{x:?}");
                assert_eq!(
                    CacheKey {
                        specialization_hash: kx.specialization_hash,
                        ..ky
                    },
                    kx,
                    "{x:?}"
                );
            }
        }
    }
}

#[cfg(test)]
mod lost_check_tests {
    //! ロストの後の操作の照らし `lost_result` と、ロストの状態の読み出しの固定（device に触らない。TASK-186）。
    use super::*;

    #[test]
    fn lost_result_passes_when_not_lost() {
        for g in [1_u64, 7, u64::MAX] {
            assert_eq!(lost_result(false, g), Ok(()));
        }
    }

    #[test]
    fn lost_result_carries_the_given_generation_when_lost() {
        for g in [1_u64, 7, u64::MAX] {
            assert_eq!(
                lost_result(true, g),
                Err(ContractError::DeviceLost { generation: g })
            );
        }
    }

    #[cfg(feature = "fault-injection")]
    #[test]
    fn is_lost_turns_true_after_the_first_lose_and_stays_true() {
        let state = LostState::default();
        let (generation, source) = (AtomicU64::new(1), AtomicU64::new(5));
        assert!(!state.is_lost());
        assert_eq!(
            state.lose(DeviceLostReason::Unknown, &generation, &source),
            Ok(true)
        );
        assert!(state.is_lost());
        assert_eq!(
            state.lose(DeviceLostReason::Unknown, &generation, &source),
            Ok(false)
        );
        assert!(state.is_lost());
    }
}

#[cfg(test)]
mod loss_detection_tests {
    //! 実際のロストの検出の判定の固定（device に触らない。どの OS でも流れる。TASK-192）。
    use super::{BufState, DEVICE_LOSS_CODES, is_device_loss_code, observe_buffer};
    use std::cell::Cell;

    #[test]
    fn only_the_four_listed_codes_are_device_loss() {
        let mut found = Vec::new();
        for code in (-2..=40).chain([isize::MIN, isize::MAX]) {
            if is_device_loss_code(code) {
                found.push(code);
            }
        }
        assert_eq!(found, vec![2, 4, 7, 11]);
        assert_eq!(DEVICE_LOSS_CODES, [2, 4, 7, 11]);
    }

    #[test]
    fn a_failed_buffer_with_a_loss_code_raises_the_mark() {
        for code in DEVICE_LOSS_CODES {
            let calls = Cell::new(0);
            let observed = observe_buffer(true, false, || {
                calls.set(calls.get() + 1);
                Some(code)
            });
            assert_eq!(observed, (BufState::Failed, true), "{code}");
            assert_eq!(calls.get(), 1);
        }
    }

    #[test]
    fn a_failed_buffer_without_a_loss_code_keeps_the_mark_down() {
        for code in [Some(0), Some(1), Some(3), Some(8), Some(12), Some(-1), None] {
            let calls = Cell::new(0);
            let observed = observe_buffer(true, false, || {
                calls.set(calls.get() + 1);
                code
            });
            assert_eq!(observed, (BufState::Failed, false), "{code:?}");
            assert_eq!(calls.get(), 1);
        }
    }

    #[test]
    fn the_code_is_not_read_unless_the_buffer_failed() {
        for (completed, state) in [(true, BufState::Done), (false, BufState::Running)] {
            let calls = Cell::new(0);
            let observed = observe_buffer(false, completed, || {
                calls.set(calls.get() + 1);
                Some(2)
            });
            assert_eq!(observed, (state, false));
            assert_eq!(calls.get(), 0);
        }
    }
}

/// `check_dispatch_args` の `dispatch_dims` の照らしの、device に触らない試験（TASK-776 のポインタ）。
///
/// 理由の文は全文で照らす。どの OS でも流れる。
#[cfg(test)]
mod dispatch_check_tests {
    use super::*;

    /// 試験の上限。
    const SMALL: [u32; 3] = [4, 4, 4];

    /// `dispatch_dims` と上限のほかは通る値にした入力で `check_dispatch_args` を呼ぶ。
    fn check(dims: [u32; 3], max: [u32; 3]) -> Result<(), ContractError> {
        check_with(dims, max, [1, 1, 1], &[])
    }

    /// `threads_per_threadgroup` と配置の slot も渡せる形。束縛と定数は渡さない。
    fn check_with(
        dims: [u32; 3],
        max: [u32; 3],
        threads: [u32; 3],
        layout_slots: &[u32],
    ) -> Result<(), ContractError> {
        check_dispatch_args(&DispatchArgs {
            dispatch_dims: dims,
            threads_per_threadgroup: threads,
            bindings: &[],
            constants: &[],
            threadgroup_memory: &[],
            layout_slots,
            pipeline_max_total_threads: 1024,
            pipeline_static_threadgroup_memory: 0,
            device_max_threadgroup_memory: 32768,
            device_max_threads_per_threadgroup: [1024, 1024, 64],
            max_dispatch_dims: max,
        })
    }

    /// `InvalidArgument` で、理由の文が `expected` と全文で同じことを照らす。
    fn assert_invalid(result: Result<(), ContractError>, expected: &str) {
        match result {
            Err(ContractError::InvalidArgument(msg)) => assert_eq!(msg, expected),
            other => panic!("expected InvalidArgument {expected:?}, got {other:?}"),
        }
    }

    // COMP-84
    /// 各軸が上限ちょうどまでの `dispatch_dims` は通る。上限が `[u32::MAX; 3]` のときは、`u32` のどの値も上限を超えない。
    #[test]
    fn dispatch_dims_pass_up_to_the_limit_on_each_axis() {
        for dims in [[1, 1, 1], [4, 1, 1], [1, 4, 1], [1, 1, 4], [4, 4, 4]] {
            assert_eq!(check(dims, SMALL), Ok(()), "{dims:?}");
        }
        assert_eq!(check([u32::MAX; 3], [u32::MAX; 3]), Ok(()));
    }

    // COMP-81
    /// どれかの軸が 0 なら、上限を超える軸があっても 0 の文を返す。
    #[test]
    fn dispatch_dims_reject_a_zero_on_any_axis_before_the_limit() {
        for dims in [
            [0, 1, 1],
            [1, 0, 1],
            [1, 1, 0],
            [0, 0, 0],
            [0, 5, 1],
            [5, 1, 0],
        ] {
            assert_invalid(check(dims, SMALL), "dispatch_dims contains zero");
        }
        assert_invalid(
            check([0, 1, 1], [u32::MAX; 3]),
            "dispatch_dims contains zero",
        );
    }

    // COMP-84
    /// どれかの軸が上限を 1 でも超えれば、上限の文を返す。
    #[test]
    fn dispatch_dims_reject_one_more_than_the_limit_on_each_axis() {
        for dims in [[5, 1, 1], [1, 5, 1], [1, 1, 5], [5, 5, 5], [u32::MAX; 3]] {
            assert_invalid(check(dims, SMALL), "dispatch_dims exceeds the limit");
        }
    }

    // COMP-81・COMP-84
    /// `dispatch_dims` の 0 と上限の超過は、`threads_per_threadgroup` の 0 と、配置にあって渡されない slot より先に当たる。
    #[test]
    fn dispatch_dims_are_checked_before_the_threads_and_the_slots() {
        assert_invalid(
            check_with([0, 1, 1], SMALL, [0, 1, 1], &[0]),
            "dispatch_dims contains zero",
        );
        assert_invalid(
            check_with([5, 1, 1], SMALL, [0, 1, 1], &[0]),
            "dispatch_dims exceeds the limit",
        );
        assert_invalid(
            check_with([4, 1, 1], SMALL, [0, 1, 1], &[0]),
            "threads_per_threadgroup contains zero",
        );
        assert_invalid(
            check_with([4, 1, 1], SMALL, [1, 1, 1], &[0]),
            "slot 0 of the binding layout is not provided",
        );
    }
}

/// 定数の長さの合計の検査と、束縛の offset の超過の拒否を、device に触らず確かめる試験（TASK-431 のポインタ）。
/// どの OS でも流れる。
#[cfg(test)]
mod constant_total_tests {
    use super::*;

    /// 束縛 1 件（slot 0・長さ 4 の確保・offset `offset`）と、渡した定数だけを持つ入力で `check_dispatch_args` を呼ぶ。
    /// 配置は束縛の slot 0 と、定数の slot をすべて含む。
    fn check(offset: u64, constants: &[ConstantArg]) -> Result<(), ContractError> {
        let mut layout: Vec<u32> = vec![0];
        layout.extend(constants.iter().map(|c| c.slot));
        check_dispatch_args(&DispatchArgs {
            dispatch_dims: [1, 1, 1],
            threads_per_threadgroup: [1, 1, 1],
            bindings: &[BindingArg {
                slot: 0,
                offset,
                buffer_len: 4,
            }],
            constants,
            threadgroup_memory: &[],
            layout_slots: &layout,
            pipeline_max_total_threads: 1024,
            pipeline_static_threadgroup_memory: 0,
            device_max_threadgroup_memory: 32768,
            device_max_threads_per_threadgroup: [1024, 1024, 64],
            max_dispatch_dims: [u32::MAX; 3],
        })
    }

    fn consts(lens: &[usize]) -> Vec<ConstantArg> {
        lens.iter()
            .enumerate()
            .map(|(i, len)| ConstantArg {
                slot: 1 + u32::try_from(i).expect("slot"),
                len: *len,
            })
            .collect()
    }

    fn assert_invalid(result: Result<(), ContractError>, expected: &str) {
        match result {
            Err(ContractError::InvalidArgument(msg)) => assert_eq!(msg, expected),
            other => panic!("expected InvalidArgument {expected:?}, got {other:?}"),
        }
    }

    /// 合計の超過の文。合計と上限の数は引数と `max_constant_total_bytes` から組み立てる。
    fn total_over(total: usize) -> String {
        format!(
            "constants total {total} bytes exceeds the limit of {} bytes",
            max_constant_total_bytes()
        )
    }

    /// 上限は 4096 で、純粋な関数が返す。
    #[test]
    fn the_total_limit_is_4096() {
        assert_eq!(max_constant_total_bytes(), 4096);
    }

    /// 合計がちょうど上限なら通り、1 バイト超えれば合計の文で拒む。1 件ごとの上限の内側の分け方でも同じ。
    #[test]
    fn total_passes_at_the_limit_and_rejects_one_more() {
        for lens in [
            &[4096][..],
            &[2048, 2048],
            &[4095, 1],
            &[1024, 1024, 1024, 1024],
        ] {
            assert_eq!(check(0, &consts(lens)), Ok(()), "{lens:?}");
        }
        for lens in [&[2048, 2049][..], &[4096, 1], &[1, 1, 4095], &[2049, 2048]] {
            assert_invalid(check(0, &consts(lens)), &total_over(lens.iter().sum()));
        }
    }

    /// 1 件ごとの上限は合計より先に当たり、文が違う。
    #[test]
    fn a_single_constant_over_the_limit_keeps_the_per_constant_message() {
        assert_invalid(
            check(0, &consts(&[4097])),
            "constant slot 1 exceeds the maximum length",
        );
        assert_invalid(check(0, &consts(&[1, 0])), "constant slot 2 is empty");
    }

    /// 合計が `usize` をあふれる列は、合計の超過とは別の文で拒む。
    #[test]
    fn total_overflow_is_rejected_with_its_own_message() {
        assert_invalid(
            check_constant_total([usize::MAX, 1]),
            "constants total overflows",
        );
        assert_invalid(
            check_constant_total([usize::MAX / 2 + 1, usize::MAX / 2 + 1]),
            "constants total overflows",
        );
        assert_invalid(check_constant_total([usize::MAX]), &total_over(usize::MAX));
        assert_eq!(check_constant_total([4096]), Ok(()));
        assert_eq!(check_constant_total(std::iter::empty()), Ok(()));
    }

    /// 4 バイトのバッファに offset 1000 の束縛は、定数の合計に関わらず offset の文で拒む。
    #[test]
    fn a_binding_offset_past_the_buffer_is_rejected() {
        assert_invalid(
            check(1000, &consts(&[4])),
            "binding slot 0 offset exceeds the buffer length",
        );
        assert_eq!(check(4, &consts(&[4])), Ok(()));
        assert_invalid(
            check(8, &consts(&[4])),
            "binding slot 0 offset exceeds the buffer length",
        );
    }
}

/// 8×8×8 の GEMM を `MslWithOptions` で作って投入する device の試験（TASK-774 のポインタ）が使う、入力・CPU の参照・誤差・判定。
/// device に触らず、どの OS でも流れる。投入する側は macOS の `imp` の試験で、この module の値を使う。
#[cfg(test)]
mod gemm8_check {
    /// 数学モード `Safe` の出力に許す最大絶対誤差（これ未満で合格）。`Fast` の誤差は判定に使わず、出力するだけ。
    pub(super) const SAFE_MAX_ABS_ERROR: f32 = 1e-3;

    /// 行列の一辺。
    pub(super) const SIDE: usize = 8;

    /// A・B の入力（どちらも `SIDE × SIDE`、行優先）。値は決定的で、符号と大きさに幅がある。
    pub(super) fn inputs() -> (Vec<f32>, Vec<f32>) {
        let a = (0..SIDE * SIDE)
            .map(|i| ((i * 37 + 11) % 17) as f32 / 8.0 - 1.0)
            .collect();
        let b = (0..SIDE * SIDE)
            .map(|i| ((i * 29 + 5) % 19) as f32 / 9.0 - 1.0)
            .collect();
        (a, b)
    }

    /// カーネルと同じ順（`k` の昇順の `fma`）で求めた CPU の参照。
    pub(super) fn reference(a: &[f32], b: &[f32]) -> Vec<f32> {
        let mut c = vec![0.0_f32; SIDE * SIDE];
        for y in 0..SIDE {
            for x in 0..SIDE {
                let mut acc = 0.0_f32;
                for k in 0..SIDE {
                    acc = a[y * SIDE + k].mul_add(b[k * SIDE + x], acc);
                }
                c[y * SIDE + x] = acc;
            }
        }
        c
    }

    /// 参照と出力の最大絶対誤差。長さが違う・非有限の要素がある（NaN を含む）ときは無限大にし、合格にさせない。
    pub(super) fn max_abs_error(reference: &[f32], actual: &[f32]) -> f32 {
        if reference.len() != actual.len() {
            return f32::INFINITY;
        }
        let mut worst = 0.0_f32;
        for (r, a) in reference.iter().zip(actual) {
            let d = (r - a).abs();
            if !d.is_finite() {
                return f32::INFINITY;
            }
            worst = worst.max(d);
        }
        worst
    }

    /// `Safe` の誤差が合格か。
    pub(super) fn safe_is_within_tolerance(error: f32) -> bool {
        error < SAFE_MAX_ABS_ERROR
    }

    /// 誤差の 1 行。
    pub(super) fn report_line(mode: &str, error: f32) -> String {
        format!("gemm8 math_mode={mode} max_abs_error={error:e}")
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn inputs_are_deterministic_and_have_the_right_size() {
            let (a, b) = inputs();
            assert_eq!((a.len(), b.len()), (64, 64));
            assert_eq!(inputs(), (a.clone(), b.clone()));
            assert!(a.iter().chain(&b).all(|v| (-1.0..=1.0).contains(v)));
            assert!(a.iter().any(|v| *v < 0.0) && a.iter().any(|v| *v > 0.0));
            assert_ne!(a, b);
        }

        #[test]
        fn reference_is_the_fma_dot_product_in_ascending_k() {
            // 単位行列との積は、もう一方をそのまま返す。
            let mut ident = vec![0.0_f32; SIDE * SIDE];
            for i in 0..SIDE {
                ident[i * SIDE + i] = 1.0;
            }
            let (a, _) = inputs();
            assert_eq!(reference(&a, &ident), a);
            assert_eq!(reference(&ident, &a), a);
            let (a, b) = inputs();
            let c = reference(&a, &b);
            let mut sum = 0.0_f32;
            for k in 0..SIDE {
                sum = a[3 * SIDE + k].mul_add(b[k * SIDE + 5], sum);
            }
            assert_eq!(c[3 * SIDE + 5].to_bits(), sum.to_bits());
        }

        #[test]
        fn max_abs_error_takes_the_worst_element_and_never_passes_bad_output() {
            let r = vec![1.0_f32, 2.0, 3.0];
            assert_eq!(max_abs_error(&r, &r), 0.0);
            assert_eq!(max_abs_error(&r, &[1.0, 2.5, 2.75]), 0.5);
            assert_eq!(max_abs_error(&r, &[1.0, 2.0]), f32::INFINITY);
            assert_eq!(max_abs_error(&r, &[1.0, f32::NAN, 3.0]), f32::INFINITY);
            assert_eq!(max_abs_error(&r, &[1.0, f32::INFINITY, 3.0]), f32::INFINITY);
        }

        #[test]
        fn safe_tolerance_is_strictly_below_one_thousandth() {
            assert!(safe_is_within_tolerance(0.0));
            assert!(safe_is_within_tolerance(9.99e-4));
            assert!(!safe_is_within_tolerance(1e-3));
            assert!(!safe_is_within_tolerance(1.1e-3));
            assert!(!safe_is_within_tolerance(f32::INFINITY));
            assert!(!safe_is_within_tolerance(f32::NAN));
        }

        #[test]
        fn report_line_has_a_fixed_shape() {
            assert_eq!(
                report_line("Fast", 1.5e-6),
                "gemm8 math_mode=Fast max_abs_error=1.5e-6"
            );
        }
    }
}
#[cfg(test)]
mod compute_requirement_tests {
    use super::*;
    use fandhe_silicon_core::capability::{CapabilityQuery, LimitsTable};
    use std::cell::Cell;

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: 1 << 20,
        max_dispatch_dims: [u32::MAX; 3],
        max_texture_size: 1 << 14,
    };

    /// 捕捉した値と、機能ごとの上書きの段階から答え、`query` の回数を数える試験用の能力。
    struct FakeCaps {
        snapshot: Option<MetalCapabilitySnapshot>,
        levels: Vec<(FeatureId, CapabilityLevel)>,
        queries: Cell<usize>,
    }

    impl FakeCaps {
        fn new(snapshot: Option<MetalCapabilitySnapshot>) -> Self {
            Self {
                snapshot,
                levels: Vec::new(),
                queries: Cell::new(0),
            }
        }

        fn with_levels(levels: &[(FeatureId, CapabilityLevel)]) -> Self {
            Self {
                levels: levels.to_vec(),
                ..Self::new(Some(MetalCapabilitySnapshot {
                    apple_family: Some(9),
                }))
            }
        }
    }

    impl Capabilities for FakeCaps {
        fn query(&self, feature: FeatureId) -> CapabilityLevel {
            self.queries.set(self.queries.get() + 1);
            match self.levels.iter().find(|(f, _)| *f == feature) {
                Some((_, level)) => *level,
                None => metal_capability_of(self.snapshot.as_ref(), feature).level,
            }
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }

        fn query_ex(&self, feature: FeatureId) -> CapabilityQuery {
            CapabilityQuery {
                level: self.query(feature),
                unsupported_reason: None,
                evidence: None,
            }
        }
    }

    fn msl() -> PipelineInput<'static> {
        PipelineInput::Msl {
            source: "",
            entry_point: "k",
        }
    }

    fn need(feature: FeatureId, required: CapabilityLevel) -> Requirement {
        Requirement { feature, required }
    }

    fn short(
        feature: FeatureId,
        required: CapabilityLevel,
        actual: CapabilityLevel,
    ) -> ContractError {
        ContractError::CapabilityInsufficient {
            feature,
            required,
            actual,
        }
    }

    fn unique() -> BindingLayout {
        BindingLayout::new(vec![0, 1])
    }

    fn accept(
        caps: &FakeCaps,
        input: &PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<Vec<Requirement>, ContractError> {
        accept_compute_request(caps, input, layout, requirements).map(|(_, merged)| merged)
    }

    // DEV-215
    #[test]
    fn declared_s0_or_unsupported_is_invalid_before_classification() {
        let caps = FakeCaps::new(None);
        let cuda_c = PipelineInput::CudaC {
            source: "",
            entry_point: "k",
        };
        let duplicated = BindingLayout::new(vec![3, 3]);
        for level in [CapabilityLevel::S0, CapabilityLevel::Unsupported] {
            let declared = [need(FEATURE_SHADER_F16, level)];
            let expected = merge_requirements(&[], &declared).err();
            assert!(matches!(expected, Some(ContractError::InvalidArgument(_))));
            assert_eq!(accept(&caps, &cuda_c, &unique(), &declared).err(), expected);
            assert_eq!(
                accept(&caps, &msl(), &duplicated, &declared).err(),
                expected
            );
        }
        assert_eq!(caps.queries.get(), 0);
    }

    #[test]
    fn input_plan_slot_and_constant_checks_come_before_the_capability_check() {
        let caps = FakeCaps::new(Some(MetalCapabilitySnapshot {
            apple_family: Some(9),
        }));
        let declared = [need(FEATURE_VULKAN_EXTERNAL_MEMORY_FD, CapabilityLevel::S1)];
        let cuda_c = PipelineInput::CudaC {
            source: "",
            entry_point: "k",
        };
        assert!(matches!(
            accept(&caps, &cuda_c, &unique(), &declared).err(),
            Some(ContractError::ArtifactRejected {
                kind: "unsupported-input",
                ..
            })
        ));
        let wgsl = PipelineInput::Wgsl {
            source: "",
            entry_point: "k",
        };
        assert_eq!(
            accept(&caps, &wgsl, &unique(), &declared).err(),
            Some(ContractError::Unsupported {
                op: "create_pipeline",
                backend: BackendKind::Metal,
            })
        );
        assert_eq!(
            accept(&caps, &msl(), &BindingLayout::new(vec![3, 3]), &declared).err(),
            Some(ContractError::InvalidArgument(
                "duplicate slot in binding layout: 3".into()
            ))
        );
        let constants = [
            FunctionConstant {
                index: 1,
                value: FunctionConstantValue::Bool(true),
            },
            FunctionConstant {
                index: 1,
                value: FunctionConstantValue::Bool(false),
            },
        ];
        let specialized = PipelineInput::MslSpecialized {
            source: "",
            entry_point: "k",
            function_constants: &constants,
        };
        let expected = prepare_constants(&constants).err();
        assert!(expected.is_some());
        assert_eq!(
            accept(&caps, &specialized, &unique(), &declared).err(),
            expected
        );
        assert_eq!(caps.queries.get(), 0);
    }

    #[test]
    fn a_vulkan_only_feature_is_short_with_unsupported() {
        let caps = FakeCaps::new(Some(MetalCapabilitySnapshot {
            apple_family: Some(9),
        }));
        let declared = [need(FEATURE_VULKAN_EXTERNAL_MEMORY_FD, CapabilityLevel::S1)];
        assert_eq!(
            accept(&caps, &msl(), &unique(), &declared).err(),
            Some(short(
                FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
                CapabilityLevel::S1,
                CapabilityLevel::Unsupported
            ))
        );
        assert_eq!(caps.queries.get(), 1);
    }

    #[test]
    fn a_failed_capture_is_short_with_s0() {
        let caps = FakeCaps::new(None);
        let declared = [need(FEATURE_SHADER_F16, CapabilityLevel::S1)];
        assert_eq!(
            accept(&caps, &msl(), &unique(), &declared).err(),
            Some(short(
                FEATURE_SHADER_F16,
                CapabilityLevel::S1,
                CapabilityLevel::S0
            ))
        );
    }

    #[test]
    fn an_s2_requirement_accepts_s3_and_s2_and_rejects_s1() {
        let caps = FakeCaps::with_levels(&[
            (FEATURE_SHADER_F16, CapabilityLevel::S3),
            (FEATURE_SUBGROUP, CapabilityLevel::S2),
            (FEATURE_SURFACE, CapabilityLevel::S1),
        ]);
        for feature in [FEATURE_SHADER_F16, FEATURE_SUBGROUP] {
            let declared = [need(feature, CapabilityLevel::S2)];
            assert!(accept(&caps, &msl(), &unique(), &declared).is_ok());
        }
        let declared = [need(FEATURE_SURFACE, CapabilityLevel::S2)];
        assert_eq!(
            accept(&caps, &msl(), &unique(), &declared).err(),
            Some(short(
                FEATURE_SURFACE,
                CapabilityLevel::S2,
                CapabilityLevel::S1
            ))
        );
    }

    #[test]
    fn only_the_first_shortage_is_reported() {
        let caps = FakeCaps::with_levels(&[
            (FEATURE_SHADER_F16, CapabilityLevel::S2),
            (FEATURE_SUBGROUP, CapabilityLevel::S1),
            (FEATURE_SURFACE, CapabilityLevel::S1),
        ]);
        let declared = [
            need(FEATURE_SHADER_F16, CapabilityLevel::S2),
            need(FEATURE_SUBGROUP, CapabilityLevel::S3),
            need(FEATURE_SURFACE, CapabilityLevel::S3),
        ];
        assert_eq!(
            accept(&caps, &msl(), &unique(), &declared).err(),
            Some(short(
                FEATURE_SUBGROUP,
                CapabilityLevel::S3,
                CapabilityLevel::S1
            ))
        );
        assert_eq!(caps.queries.get(), 2);

        let both = [
            need(FEATURE_SHADER_F16, CapabilityLevel::S1),
            need(FEATURE_SHADER_F16, CapabilityLevel::S2),
        ];
        assert_eq!(
            accept(&caps, &msl(), &unique(), &both).ok(),
            Some(vec![need(FEATURE_SHADER_F16, CapabilityLevel::S2)])
        );
    }

    #[test]
    fn an_empty_declaration_does_not_query() {
        let caps = FakeCaps::new(None);
        assert_eq!(accept(&caps, &msl(), &unique(), &[]).ok(), Some(Vec::new()));
        assert_eq!(caps.queries.get(), 0);
    }
}
