//! 要素数 1 の f32 の加算を 1 つずつ投入して、投入ごとの時刻を集める腕の、OS に依らない部分（TASK-2950 のポインタ）。
//!
//! macOS 向けの橋の module `metal` の `run_single_element_add_gpu_times` が呼ぶ。ここには結果の型と、
//! 投入の回数・dispatch の大きさ・束縛の宣言の検査、GPU の時刻の秒の差を整数の ns にする純粋な関数だけを置く。
//! device・時計・ファイルには触れず、`unsafe` を書かない。

use fandhe_silicon_core::execution::DType;
use fandhe_silicon_core::execution::{
    OperandBinding, OperandConstant, OperandSpec, validate_dispatch_operands,
};

use std::time::Duration;

use crate::ArmError;

/// 加算の 1 つの束縛が持つ要素数。
pub const ELEMENTS: u32 = 1;

/// 1 つの束縛のバイト数（f32 が [`ELEMENTS`] 要素）。
pub const BUFFER_BYTES: u64 = ELEMENTS_U64 * 4;

/// [`ELEMENTS`] を `u64` にした値。`u32` から `u64` への変換で値は失われない。
const ELEMENTS_U64: u64 = ELEMENTS as u64;

/// 束縛（buffer 0〜2）の数。
pub const BINDING_COUNT: usize = 3;

/// 3 つの束縛の offset（バイト）。
///
/// 橋の module の `bind_buffers` は offset を 0 に固定して束縛する。検査に渡す値と実際の束縛を揃えるため、
/// すべて 0 であることをコンパイル時に縛る。0 以外にするときは `bind_buffers` の形も変える必要がある。
pub const BINDING_OFFSETS: [u64; BINDING_COUNT] = [0; BINDING_COUNT];

const _: () = {
    let mut i = 0;
    while i < BINDING_COUNT {
        assert!(BINDING_OFFSETS[i] == 0);
        i += 1;
    }
};

/// dispatch の threadgroup の数（検査と dispatch の両方で使う）。
pub const DISPATCH_GROUPS: [usize; 3] = [1, 1, 1];

/// dispatch の threadgroup あたりのスレッド数（検査と dispatch の両方で使う）。
pub const DISPATCH_THREADS: [usize; 3] = [1, 1, 1];

/// 定数（`numel`）を `setBytes` で渡す index。[`CONSTANT_SLOT`] と同じ値。
pub const CONSTANT_INDEX: usize = 3;

const _: () = assert!(CONSTANT_SLOT as usize == CONSTANT_INDEX);

/// 定数（`numel`）の slot。
pub const CONSTANT_SLOT: u32 = 3;

/// 1 回の呼び出しで投入できる回数の上限。出力の f32 が投入の回数を正確に数えられる最大の整数（2 の 24 乗）。
pub const MAX_LAUNCHES: usize = 1 << 24;

/// 加算の最初の入力（読み取りの `current` の初期値）。
pub const INITIAL_VALUE: f32 = 0.0;

/// 加算の加数（定数のバッファの値）。投入のたびに出力へ足される。
pub const ADDEND_VALUE: f32 = 1.0;

/// 1 回の投入の時刻。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchTime {
    /// 検査から `commit` の直後までの CPU の時間（ns）。
    pub cpu_ns: u64,
    /// `GPUEndTime − GPUStartTime` を整数の ns にした値。
    pub gpu_ns: u64,
}

/// 投入を並べた結果。先頭の `warmup` 回と、続く計測の回の時刻を分けて持つ。
#[derive(Debug, Clone, PartialEq)]
pub struct SingleAddGpuTimes {
    /// 計測の前に置いた投入の時刻。
    pub warmup: Vec<LaunchTime>,
    /// 計測の区間の投入の時刻。
    pub measured: Vec<LaunchTime>,
    /// pipeline が受け付ける threadgroup あたりのスレッド数の上限。
    pub max_total_threads_per_threadgroup: usize,
    /// 投入に使った device が返した名前（変換せずそのまま持つ）。
    pub device_name: String,
    /// 最後の投入の出力の値。投入の総数を `f32` にした値と一致したものだけがここに入る。
    pub final_value: f32,
}

/// 投入の回数を検査し、合計を返す。
///
/// 計測の回数が 0、合計があふれる、合計が [`MAX_LAUNCHES`] を超える（最後の値の照らしが正確でなくなる）ときは `Err`。
/// warmup の回数は 0 でもよい。
pub fn check_launch_counts(warmup: usize, measured: usize) -> Result<usize, ArmError> {
    if measured == 0 {
        return Err(ArmError::LengthMismatch);
    }
    let total = warmup.checked_add(measured).ok_or(ArmError::Overflow)?;
    if total > MAX_LAUNCHES {
        return Err(ArmError::Overflow);
    }
    Ok(total)
}

/// dispatch の大きさを検査する。どの成分も 0 でなく `u32::MAX` 以下で、スレッド数の積が上限以下であること。
pub fn check_dispatch_dims(
    groups: [usize; 3],
    threads: [usize; 3],
    max_threads: usize,
) -> Result<(), ArmError> {
    let bad = |v: &usize| *v == 0 || u32::try_from(*v).is_err();
    if groups.iter().any(bad) || threads.iter().any(bad) {
        return Err(ArmError::LengthMismatch);
    }
    let total = threads
        .iter()
        .try_fold(1_usize, |acc, &t| acc.checked_mul(t))
        .ok_or(ArmError::Overflow)?;
    if total > max_threads {
        return Err(ArmError::ThreadsExceeded);
    }
    Ok(())
}

/// 束縛 3 つと定数 1 つの宣言を、共通の層の検査 `validate_dispatch_operands` に当てる。
///
/// 宣言は buffer 0〜2 が f32 の 1 要素、buffer 3 が u32 の 1 つ。束縛の offset は 0 で、容量は `buffer_lens`、
/// 上限は `max_buffer_bytes`。違反は固定の `Err(LengthMismatch)` にし、文言は持ち越さない。
pub fn check_operands(
    buffer_lens: [u64; BINDING_COUNT],
    max_buffer_bytes: u64,
) -> Result<(), ArmError> {
    // 宣言の形は `ELEMENTS` から導き、バッファの確保と `numel` と同じ定数を見る。
    static SHAPE: [u64; 1] = [ELEMENTS_U64];
    static STRIDE: [i64; 1] = [1];
    let buffer_spec = |slot: u32| OperandSpec {
        slot,
        dtype: DType::F32,
        shape: &SHAPE,
        stride: &STRIDE,
        alignment: 4,
    };
    let declared = [
        buffer_spec(0),
        buffer_spec(1),
        buffer_spec(2),
        OperandSpec {
            slot: CONSTANT_SLOT,
            dtype: DType::U32,
            shape: &[],
            stride: &[],
            alignment: 0,
        },
    ];
    let bindings = [
        OperandBinding {
            slot: 0,
            offset: BINDING_OFFSETS[0],
        },
        OperandBinding {
            slot: 1,
            offset: BINDING_OFFSETS[1],
        },
        OperandBinding {
            slot: 2,
            offset: BINDING_OFFSETS[2],
        },
    ];
    let numel = ELEMENTS.to_ne_bytes();
    let consts = [OperandConstant {
        slot: CONSTANT_SLOT,
        bytes: &numel,
    }];
    validate_dispatch_operands(
        &declared,
        &bindings,
        &consts,
        |b| {
            usize::try_from(b.slot)
                .ok()
                .and_then(|i| buffer_lens.get(i))
                .copied()
        },
        max_buffer_bytes,
    )
    .map_err(|_| ArmError::LengthMismatch)
}

/// 束縛ごとの offset がバッファ長より小さいことを確かめる。
///
/// 橋の module が command buffer とエンコーダを作った後、dispatch の前に呼ぶ。1 つでも長さ以上なら `Err(LengthMismatch)`。
pub fn check_binding_offsets(
    offsets: [u64; BINDING_COUNT],
    buffer_lens: [u64; BINDING_COUNT],
) -> Result<(), ArmError> {
    if offsets.iter().zip(buffer_lens).any(|(o, len)| *o >= len) {
        return Err(ArmError::LengthMismatch);
    }
    Ok(())
}

/// 投入の番号 `index`（0 始まり）が warmup の区間に入るかを返す。
pub fn is_warmup_launch(index: usize, warmup: usize) -> bool {
    index < warmup
}

/// 最後の値が、投入の総数を `f32` にした値と一致することを確かめる。値が無い・不一致は `Err(OutputMismatch)`。
///
/// `total` は [`MAX_LAUNCHES`] 以下で `f32` が正確に表せる。それを超える値は `Err(Overflow)`。
pub fn check_final_value(last: Option<f32>, total: usize) -> Result<(), ArmError> {
    if total > MAX_LAUNCHES {
        return Err(ArmError::Overflow);
    }
    let expected = u32::try_from(total).map_err(|_| ArmError::Overflow)? as f32;
    if last == Some(expected) {
        Ok(())
    } else {
        Err(ArmError::OutputMismatch)
    }
}

/// `GPUStartTime`・`GPUEndTime`（秒）の差を `round((end − start) × 1e9)`（0.5 は 0 から遠い側）で整数の ns にする。
///
/// 非有限・始まりが 0 以下・終わりが始まりより前・結果が `u64` に収まらない値は、`as` で潰さず `Err(InvalidGpuTime)` にする。
pub fn gpu_ns_from_seconds(start: f64, end: f64) -> Result<u64, ArmError> {
    if !start.is_finite() || !end.is_finite() || start <= 0.0 || end < start {
        return Err(ArmError::InvalidGpuTime);
    }
    let ns = ((end - start) * 1e9).round();
    // `u64::MAX as f64` は 2 の 64 乗に丸まるので、等しい値も収まらない側に入れる。
    if !ns.is_finite() || !(0.0..18_446_744_073_709_551_616.0).contains(&ns) {
        return Err(ArmError::InvalidGpuTime);
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(ns as u64)
}

/// CPU の経過時間と GPU の開始・終了の秒から、1 回の投入の [`LaunchTime`] を作る。
///
/// `cpu_ns` は経過時間の ns で、`u64` に収まらなければ `Err(Overflow)`。`gpu_ns` は [`gpu_ns_from_seconds`] の値で、
/// 不正な時刻は `Err(InvalidGpuTime)`。橋の module が完了の待ちと状態の確認の後に呼ぶ。
pub fn launch_time(
    elapsed: Duration,
    gpu_start: f64,
    gpu_end: f64,
) -> Result<LaunchTime, ArmError> {
    let cpu_ns = u64::try_from(elapsed.as_nanos()).map_err(|_| ArmError::Overflow)?;
    let gpu_ns = gpu_ns_from_seconds(gpu_start, gpu_end)?;
    Ok(LaunchTime { cpu_ns, gpu_ns })
}

/// device の名前を持つ文字列の上限（バイト）。これを超える名前は拒む。
pub const MAX_DEVICE_NAME_BYTES: usize = 256;

/// 上限を超えて書こうとした時点で `fmt::Error` を返す、書き込み先。確保は作るときの 1 回だけで、後から伸びない。
///
/// 超えようとしたことは `overflowed` にも残す（表示の実装が書き込みの `fmt::Error` を捨てて `Ok(())` を返しても拒める）。
struct BoundedWriter {
    text: String,
    max: usize,
    overflowed: bool,
}

impl std::fmt::Write for BoundedWriter {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let fits = self
            .text
            .len()
            .checked_add(s.len())
            .is_some_and(|total| total <= self.max);
        if !fits {
            self.overflowed = true;
            return Err(std::fmt::Error);
        }
        self.text.push_str(s);
        Ok(())
    }
}

/// `value` の表示を、`max` バイトまでの `String` にする。
///
/// 領域は先に `max` バイトだけ確保し、超えて書こうとした時点で `Err(AllocationFailed)` を返す
/// （確保できないときも同じ）。表示の実装が書き込みの失敗を捨てて `Ok(())` を返しても、超えようとしていれば拒む。
/// 橋の module が device の名前の読み出しに使う。
pub fn display_bounded(value: &impl std::fmt::Display, max: usize) -> Result<String, ArmError> {
    use std::fmt::Write as _;
    let mut text = String::new();
    text.try_reserve_exact(max)
        .map_err(|_| ArmError::AllocationFailed)?;
    let mut writer = BoundedWriter {
        text,
        max,
        overflowed: false,
    };
    let written = write!(writer, "{value}");
    if written.is_err() || writer.overflowed {
        return Err(ArmError::AllocationFailed);
    }
    Ok(writer.text)
}
