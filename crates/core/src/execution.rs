//! 3 段で受け渡す実行まわりの共通の型。パイプライン生成の入力の型・引数の宣言の型・キャッシュキーの型・間接実行の引数の型・パイプライン統計のフラグの組と問合せの組の指定・個数・解決先の検査を置く（TASK-470・TASK-1878・TASK-1877 のポインタ）。
//!
//! 上（`fandhe-silicon-upper`）や下-2（`fandhe-silicon-exec`）が組み立てた入力を、
//! 下-1（`fandhe-silicon-contract`）の背後実装が受け取るときの形を定める。
//! ここには型の定義と、型に固有の定数を返す関数、引数の宣言の C4〜C8 を判定する純粋関数（`dispatch_check`）、引数の宣言の C1・C3 を判定する純粋関数（`declared_check`）、引数の宣言の C1・C3 と C4〜C8 を続けて判定する純粋関数（`operand_check`）、間接実行の引数の固定長の構造体とバイト列との変換・開始位置の整列と範囲の検査・`first_instance` の判定（`indirect_args`）、パイプライン統計のフラグの組と問合せの結果の大きさ・位置・問合せの組の指定・個数と解決先の検査（`query_check`）を置き、コンパイル・チップ固有の型は持たない。
//! 入力は借用で持つので、確保も所有権の移動も起きない。

mod checked_bindings;
mod compute;
mod declared_check;
mod device_wide;
mod dispatch_check;
mod dispatch_options;
mod dry_run;
mod indirect_args;
mod launch_check;
mod operand_check;
#[cfg(feature = "hot-reload")]
mod pipeline_artifacts;
mod pipeline_options;
#[cfg(feature = "shader-validation")]
mod pipeline_shader_validation;
mod query_check;
mod submit;

pub use checked_bindings::CheckedBindings;
pub use compute::{
    Binding, BindingLayout, ComputeOps, ConstantBinding, PipelineHandle, ThreadgroupMemory,
};
pub use declared_check::validate_declared_operands;
#[cfg(feature = "native-blocking-wait")]
pub use device_wide::wait_each;
pub use device_wide::{fold_device_poll, fold_instance_poll};
pub use dispatch_check::{
    OperandBinding, OperandConstant, required_bytes, validate_dispatch_operands,
};
pub use dispatch_options::{
    DispatchOptions, DispatchTimestampWrites, validate_dispatch_timestamp_writes,
};
pub use dry_run::{DryRunReport, dry_run_dispatch};
pub use indirect_args::{
    DispatchIndirectArgs, DrawIndexedIndirectArgs, DrawIndirectArgs, FirstInstanceDecision,
    first_instance_decision, validate_indirect_args_range,
};
pub use launch_check::{
    IndirectDispatchDecision, IndirectDispatchSkip, ThreadgroupLimits, indirect_dispatch_decision,
    validate_constant_alignment, validate_threadgroup, validate_threadgroup_declaration,
};
pub use operand_check::validate_operands;
#[cfg(feature = "hot-reload")]
pub use pipeline_artifacts::{ArtifactNumber, PipelineArtifactLedger};
pub use pipeline_options::ComputePipelineOptions;
#[cfg(feature = "shader-validation")]
pub use pipeline_shader_validation::PipelineShaderValidation;
pub use query_check::{
    PipelineStatisticsFlags, QUERY_RESOLVE_BUFFER_ALIGNMENT, QUERY_SET_MAX_QUERIES, QUERY_SIZE,
    query_stride, validate_query_resolve, validate_query_set_count, validate_query_set_desc,
};
#[cfg(feature = "graphics")]
pub(crate) use submit::EncoderCloser;
#[doc(hidden)]
pub use submit::{__BackendEncoderCloser, __BackendSharedEncoderCloser, __backend_next_encoder_id};
pub use submit::{CommandEncoder, CommandQueue, GpuTiming, QueueDescriptor, SubmitToken};

use crate::shader_runtime_checks::WgslOptions;

/// 相互運用で取り込んだセマフォを `submit` に結び付ける不透明なハンドル。
///
/// `ext-interop` の有無によらず置く。投入の型（`submit` モジュール）が `wait` の引数にこの型を使う。
/// 定義は `execution` の直下に置く（公開 API の検査が定義のパスを `execution` の中に限るため）。
/// 背後実装は `__backend_` で始まる口で作り、読み出す。
#[derive(Debug)]
pub struct ImportedSemaphoreHandle {
    id: u64,
}

impl ImportedSemaphoreHandle {
    /// 背後実装向けの組み立ての口。
    #[doc(hidden)]
    pub fn __backend_new(id: u64) -> Self {
        Self { id }
    }

    /// 背後実装向けの読み出しの口。
    #[doc(hidden)]
    pub fn __backend_id(&self) -> u64 {
        self.id
    }
}

/// MSL の算術関数の扱い（数学モード）。
///
/// `#[non_exhaustive]` なので、後から variant を足しても外の crate の `match` は壊れない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MslMathMode {
    /// 安全側の算術（NaN・無限大の扱いを保つ）。
    Safe,
    /// 速さを優先する算術。
    Fast,
}

/// MSL の浮動小数点関数の精度の選択。
///
/// `#[non_exhaustive]` なので、後から variant を足せる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MslFloatFunctions {
    /// 速い版の関数を使う。
    Fast,
    /// 精度を優先した版の関数を使う。
    Precise,
}

/// function constant に与える値。
///
/// `#[non_exhaustive]` なので、後から型を足せる。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum FunctionConstantValue {
    /// 32 ビット符号なし整数。
    U32(u32),
    /// 真偽値。
    Bool(bool),
    /// 32 ビット符号つき整数。
    I32(i32),
    /// 32 ビット浮動小数。
    F32(f32),
}

/// function constant 1 件（番号と値の組）。
#[derive(Debug, Clone, Copy)]
pub struct FunctionConstant {
    /// シェーダ側で宣言された function constant の番号。
    pub index: u32,
    /// その番号に与える値。
    pub value: FunctionConstantValue,
}

/// 定数を指す鍵。番号で指すか、名前で指す。
///
/// `#[non_exhaustive]` なので、後から指し方を足せる。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum PipelineConstantKey<'a> {
    /// 番号で指す。
    Id(u32),
    /// 名前で指す。名前は借用で持つ。
    Name(&'a str),
}

/// 鍵と値の組 1 件。
///
/// ```
/// use fandhe_silicon_core::execution::{
///     FunctionConstantValue, PipelineConstant, PipelineConstantKey,
/// };
///
/// let c = PipelineConstant {
///     key: PipelineConstantKey::Id(3),
///     value: FunctionConstantValue::I32(-1),
/// };
/// assert!(matches!(c.key, PipelineConstantKey::Id(3)));
/// assert!(matches!(c.value, FunctionConstantValue::I32(-1)));
/// ```
#[derive(Debug, Clone, Copy)]
pub struct PipelineConstant<'a> {
    /// 値を与える先の鍵。
    pub key: PipelineConstantKey<'a>,
    /// 鍵に与える値。
    pub value: FunctionConstantValue,
}

/// CUDA C のコンパイルに渡す定数の定義 1 件（名前と型つきの値）。
///
/// 値の字句は型から作られ、呼び出し側の文字列は使われない。名前の検査は NVRTC の引数を作る段で行う。
///
/// ```
/// use fandhe_silicon_core::execution::{CudaDefine, FunctionConstantValue};
///
/// let d = CudaDefine { name: "TILE", value: FunctionConstantValue::U32(16) };
/// assert_eq!(d.name, "TILE");
/// assert!(matches!(d.value, FunctionConstantValue::U32(16)));
/// ```
#[derive(Debug, Clone, Copy)]
pub struct CudaDefine<'a> {
    /// 定義するマクロの名前。
    pub name: &'a str,
    /// マクロに与える値。
    pub value: FunctionConstantValue,
}

/// CUDA C のコンパイルの選択を持つ値。
///
/// include の探索先の並び・fmad の真偽・seed・定数の定義の並びを保持するだけで、値の検査はしない。
/// 既定は探索先が空・fmad が `true`・seed が `None`・定義が空。`#[non_exhaustive]` なので、
/// 外の crate は構造体式で作れず、[`CudaCOptions::new`]（または `Default`）と `with_*` で作る。
///
/// ```
/// use fandhe_silicon_core::execution::CudaCOptions;
///
/// let d = CudaCOptions::new();
/// assert!(d.include_paths.is_empty());
/// assert!(d.fmad);
/// assert_eq!(d.seed, None);
///
/// let o = CudaCOptions::new()
///     .with_include_paths(&["inc"])
///     .with_fmad(false)
///     .with_seed(7);
/// assert!(d.defines.is_empty());
/// assert_eq!(o.include_paths, &["inc"]);
/// assert!(!o.fmad);
/// assert_eq!(o.seed, Some(7));
///
/// use fandhe_silicon_core::execution::{CudaDefine, FunctionConstantValue};
/// let defs = [CudaDefine { name: "N", value: FunctionConstantValue::I32(4) }];
/// let p = CudaCOptions::new().with_defines(&defs);
/// assert_eq!(p.defines.len(), 1);
/// assert_eq!(p.defines[0].name, "N");
/// ```
///
/// 外の crate からの構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::execution::CudaCOptions;
///
/// let _ = CudaCOptions { include_paths: &[], fmad: true, seed: None, defines: &[] };
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct CudaCOptions<'a> {
    /// include の探索先の並び。
    pub include_paths: &'a [&'a str],
    /// fmad（積和の融合）を許すか。
    pub fmad: bool,
    /// seed の値。指定が無ければ `None`。
    pub seed: Option<u64>,
    /// 定数の定義の並び。渡した順に NVRTC の引数へ写される。
    pub defines: &'a [CudaDefine<'a>],
}

impl<'a> CudaCOptions<'a> {
    /// 既定の値（探索先が空・fmad が `true`・seed が `None`・定義が空）を作る。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            include_paths: &[],
            fmad: true,
            seed: None,
            defines: &[],
        }
    }

    /// include の探索先の並びを置き換えた値を返す。
    #[must_use]
    pub const fn with_include_paths(mut self, include_paths: &'a [&'a str]) -> Self {
        self.include_paths = include_paths;
        self
    }

    /// fmad の真偽を置き換えた値を返す。
    #[must_use]
    pub const fn with_fmad(mut self, fmad: bool) -> Self {
        self.fmad = fmad;
        self
    }

    /// seed を `Some(seed)` にした値を返す。
    #[must_use]
    pub const fn with_seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }

    /// 定数の定義の並びを置き換えた値を返す。
    #[must_use]
    pub const fn with_defines(mut self, defines: &'a [CudaDefine<'a>]) -> Self {
        self.defines = defines;
        self
    }
}

impl Default for CudaCOptions<'_> {
    fn default() -> Self {
        Self::new()
    }
}

/// パイプライン生成に渡す成果物と入口名の組。
///
/// 各 variant は受け取る成果物の種類を表す。成果物と入口名は借用で、
/// 生成が終わるまで呼び出し側が生かしておく。`#[non_exhaustive]` なので、
/// 後から variant を足しても外の crate の `match` は壊れない。
#[derive(Debug)]
#[non_exhaustive]
pub enum PipelineInput<'a> {
    /// MSL のソース。
    Msl {
        /// MSL のソース文字列。
        source: &'a str,
        /// 入口の関数名。
        entry_point: &'a str,
    },
    /// SPIR-V のワード列。
    SpirV {
        /// SPIR-V のワード列。
        words: &'a [u32],
        /// 入口の関数名。
        entry_point: &'a str,
    },
    /// CUDA C のソース。
    CudaC {
        /// CUDA C のソース文字列。
        source: &'a str,
        /// 入口の関数名。
        entry_point: &'a str,
    },
    /// PTX のテキスト。
    Ptx {
        /// PTX のテキスト。
        source: &'a str,
        /// 入口の関数名。
        entry_point: &'a str,
    },
    /// DXIL のバイト列。
    Dxil {
        /// DXIL のバイト列。
        bytes: &'a [u8],
        /// 入口の関数名。
        entry_point: &'a str,
    },
    /// WGSL のソース。
    Wgsl {
        /// WGSL のソース文字列。
        source: &'a str,
        /// 入口の関数名。
        entry_point: &'a str,
    },
    /// function constant で特殊化する MSL のソース。
    MslSpecialized {
        /// MSL のソース文字列。
        source: &'a str,
        /// 入口の関数名。
        entry_point: &'a str,
        /// 特殊化に使う function constant の並び。
        function_constants: &'a [FunctionConstant],
    },
    /// コンパイルの選択を伴う MSL のソース。
    MslWithOptions {
        /// MSL のソース文字列。
        source: &'a str,
        /// 入口の関数名。
        entry_point: &'a str,
        /// 算術の数学モード。
        math_mode: MslMathMode,
    },
    /// 特殊化とコンパイルの選択を両方伴う MSL のソース。
    MslSpecializedWithOptions {
        /// MSL のソース文字列。
        source: &'a str,
        /// 入口の関数名。
        entry_point: &'a str,
        /// 特殊化に使う function constant の並び。
        function_constants: &'a [FunctionConstant],
        /// 算術の数学モード。
        math_mode: MslMathMode,
        /// 浮動小数点関数の精度の選択。
        float_functions: MslFloatFunctions,
    },
    /// コンパイルの選択を伴う CUDA C のソース。
    CudaCWithOptions {
        /// CUDA C のソース文字列。
        source: &'a str,
        /// 入口の関数名。
        entry_point: &'a str,
        /// コンパイルの選択。
        options: CudaCOptions<'a>,
    },
    /// 実行時の検査の指定を伴う WGSL のソース。
    ///
    /// 受けない背後実装は `Wgsl` と同じ `ContractError::Unsupported` を返す。
    WgslWithOptions {
        /// WGSL のソース文字列。
        source: &'a str,
        /// 入口の関数名。
        entry_point: &'a str,
        /// 実行時の検査の指定。
        options: WgslOptions,
    },
    /// コンパイル済みの Metal のライブラリ（`metallib`）のバイト列。
    ///
    /// ソースからはコンパイルし直さない。function constant の値は渡せない。
    /// Metal の背後実装には、信頼できる `metallib` だけを渡す。この形式には公式の文書が無い。背後実装は渡された中身の
    /// 形を先に照らして、読めない形を `ContractError::ArtifactRejected`（`kind` は `"metallib"`）で断るが、
    /// 通った中身が安全だとは保証しない。壊れた中身を読み込んだプロセスが、値を返さずに止まることがある。
    /// 受けない背後実装は、下位の API を呼ぶ前に `ContractError::ArtifactRejected`（`kind` は `"unsupported-input"`）を返す。
    /// Metal の背後実装は、キャッシュの入れ物との組（`ComputeOps::create_pipeline_reported`）を `ContractError::Unsupported` で
    /// 断る。取り出すキャッシュのデータに読み込み元のパスが入ることがあるため。
    Metallib {
        /// `metallib` のファイルの中身。
        bytes: &'a [u8],
        /// 入口の関数名。
        entry_point: &'a str,
    },
}

/// 引数 1 要素の型。
///
/// `#[non_exhaustive]` なので、後から variant を足しても外の crate の `match` は壊れない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DType {
    /// 32 bit 浮動小数点。
    F32,
    /// 16 bit 浮動小数点（binary16）。
    F16,
    /// 符号なし 32 bit 整数。
    U32,
    /// 符号付き 32 bit 整数。
    I32,
    /// 真偽値。
    Bool,
    /// 成分が 32 bit 浮動小数点の複素数（実部、虚部の順）。
    ComplexF32,
    /// 成分が binary16 の複素数（実部、虚部の順）。
    ComplexF16,
}

impl DType {
    /// 1 要素のバイト数を返す（`ComplexF32` は 8、`F32`・`U32`・`I32`・`ComplexF16` は 4、`F16` は 2、`Bool` は 1）。
    #[must_use]
    pub const fn byte_size(self) -> u64 {
        match self {
            Self::ComplexF32 => 8,
            Self::F32 | Self::U32 | Self::I32 | Self::ComplexF16 => 4,
            Self::F16 => 2,
            Self::Bool => 1,
        }
    }
}

/// 引数 1 つの宣言。
///
/// 形と stride は借用で持つので、確保も所有権の移動も起きない。
/// この型自体は値を保持するだけで、検査と必要バイト数の計算は `validate_declared_operands`・`validate_dispatch_operands`・`validate_operands`・`required_bytes` が行う。
#[derive(Debug, Clone, Copy)]
pub struct OperandSpec<'a> {
    /// 束縛の番号。
    pub slot: u32,
    /// 要素の型。
    pub dtype: DType,
    /// 各次元の要素数。
    pub shape: &'a [u64],
    /// 各次元の stride。
    pub stride: &'a [i64],
    /// offset の境界のバイト数。
    pub alignment: u32,
}

/// パイプラインのキャッシュを引くためのキー。
///
/// 値を保持するだけで、ハッシュの計算やキーの組み立てはしない。
/// 全フィールドが等価比較とハッシュに使われるので、1 つでも違えば別のキーになる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheKey {
    /// ソースのハッシュ値。
    pub source_hash: u64,
    /// コンパイラの識別名。
    pub compiler_id: &'static str,
    /// コンパイラの版の値。
    pub compiler_version: u64,
    /// ビルドの対象の名前。
    pub target: &'static str,
    /// コンパイルの選択のハッシュ値。
    pub options_hash: u64,
    /// 境界の検査を有効にしたか。
    pub bounds_checked: bool,
    /// 特殊化の値のハッシュ値。
    pub specialization_hash: u64,
    /// ドライバの版の値。取れないときは `None`。
    pub driver_version: Option<u64>,
}
/// 列挙型の網羅の試験（TASK-470 のポインタ）。
///
/// 同じ crate の中では `#[non_exhaustive]` が効かないので、`_` の腕を持たない `match` が書ける。
/// variant を足すとこのコンパイルが落ち、試験の更新が要る。外の crate からは `_` が要る
/// （`crates/core/tests/execution_type_coverage.rs`）。
#[cfg(test)]
mod tests {
    use super::*;

    fn pipeline_index(input: &PipelineInput<'_>) -> usize {
        match input {
            PipelineInput::Msl { .. } => 0,
            PipelineInput::SpirV { .. } => 1,
            PipelineInput::CudaC { .. } => 2,
            PipelineInput::Ptx { .. } => 3,
            PipelineInput::Dxil { .. } => 4,
            PipelineInput::Wgsl { .. } => 5,
            PipelineInput::MslSpecialized { .. } => 6,
            PipelineInput::MslWithOptions { .. } => 7,
            PipelineInput::MslSpecializedWithOptions { .. } => 8,
            PipelineInput::CudaCWithOptions { .. } => 9,
            PipelineInput::WgslWithOptions { .. } => 10,
            PipelineInput::Metallib { .. } => 11,
        }
    }

    #[test]
    fn execution_pipeline_input_has_twelve_variants() {
        let e = "main";
        let fc: &[FunctionConstant] = &[];
        let inputs = [
            PipelineInput::Msl {
                source: "",
                entry_point: e,
            },
            PipelineInput::SpirV {
                words: &[],
                entry_point: e,
            },
            PipelineInput::CudaC {
                source: "",
                entry_point: e,
            },
            PipelineInput::Ptx {
                source: "",
                entry_point: e,
            },
            PipelineInput::Dxil {
                bytes: &[],
                entry_point: e,
            },
            PipelineInput::Wgsl {
                source: "",
                entry_point: e,
            },
            PipelineInput::MslSpecialized {
                source: "",
                entry_point: e,
                function_constants: fc,
            },
            PipelineInput::MslWithOptions {
                source: "",
                entry_point: e,
                math_mode: MslMathMode::Safe,
            },
            PipelineInput::MslSpecializedWithOptions {
                source: "",
                entry_point: e,
                function_constants: fc,
                math_mode: MslMathMode::Fast,
                float_functions: MslFloatFunctions::Precise,
            },
            PipelineInput::CudaCWithOptions {
                source: "",
                entry_point: e,
                options: CudaCOptions::new(),
            },
            PipelineInput::WgslWithOptions {
                source: "",
                entry_point: e,
                options: WgslOptions::new(),
            },
            PipelineInput::Metallib {
                bytes: &[],
                entry_point: e,
            },
        ];
        let mut seen = [false; 12];
        for input in &inputs {
            seen[pipeline_index(input)] = true;
        }
        assert!(seen.iter().all(|s| *s));
        assert_eq!(inputs.len(), 12);
    }

    #[test]
    fn execution_small_enums_have_expected_variants() {
        let modes = [MslMathMode::Safe, MslMathMode::Fast];
        for m in modes {
            match m {
                MslMathMode::Safe | MslMathMode::Fast => {}
            }
        }
        assert_ne!(modes[0], modes[1]);

        let funcs = [MslFloatFunctions::Fast, MslFloatFunctions::Precise];
        for f in funcs {
            match f {
                MslFloatFunctions::Fast | MslFloatFunctions::Precise => {}
            }
        }
        assert_ne!(funcs[0], funcs[1]);

        let values = [
            FunctionConstantValue::U32(1),
            FunctionConstantValue::Bool(true),
            FunctionConstantValue::I32(-1),
            FunctionConstantValue::F32(1.5),
        ];
        for v in values {
            match v {
                FunctionConstantValue::U32(_)
                | FunctionConstantValue::Bool(_)
                | FunctionConstantValue::I32(_)
                | FunctionConstantValue::F32(_) => {}
            }
        }
        assert!(matches!(values[0], FunctionConstantValue::U32(1)));
        assert!(matches!(values[1], FunctionConstantValue::Bool(true)));
        assert!(matches!(values[2], FunctionConstantValue::I32(-1)));
        match values[3] {
            FunctionConstantValue::F32(x) => assert_eq!(x.to_bits(), 1.5f32.to_bits()),
            _ => panic!("expected F32"),
        }

        let keys = [PipelineConstantKey::Id(0), PipelineConstantKey::Name("n")];
        for k in keys {
            match k {
                PipelineConstantKey::Id(_) | PipelineConstantKey::Name(_) => {}
            }
        }
        assert!(matches!(keys[0], PipelineConstantKey::Id(0)));
        assert!(matches!(keys[1], PipelineConstantKey::Name("n")));
    }

    #[test]
    fn execution_pipeline_constant_keeps_key_and_value() {
        let keys = [PipelineConstantKey::Id(7), PipelineConstantKey::Name("k")];
        let values = [
            FunctionConstantValue::U32(5),
            FunctionConstantValue::Bool(false),
            FunctionConstantValue::I32(-9),
            FunctionConstantValue::F32(2.5),
        ];
        for key in keys {
            for value in values {
                let a = PipelineConstant { key, value };
                let b = a;
                for c in [a, b] {
                    match (c.key, key) {
                        (PipelineConstantKey::Id(x), PipelineConstantKey::Id(y)) => {
                            assert_eq!(x, y)
                        }
                        (PipelineConstantKey::Name(x), PipelineConstantKey::Name(y)) => {
                            assert_eq!(x, y)
                        }
                        _ => panic!("key kind changed"),
                    }
                    match (c.value, value) {
                        (FunctionConstantValue::U32(x), FunctionConstantValue::U32(y)) => {
                            assert_eq!(x, y)
                        }
                        (FunctionConstantValue::Bool(x), FunctionConstantValue::Bool(y)) => {
                            assert_eq!(x, y)
                        }
                        (FunctionConstantValue::I32(x), FunctionConstantValue::I32(y)) => {
                            assert_eq!(x, y)
                        }
                        (FunctionConstantValue::F32(x), FunctionConstantValue::F32(y)) => {
                            assert_eq!(x.to_bits(), y.to_bits())
                        }
                        _ => panic!("value kind changed"),
                    }
                }
            }
        }
    }

    #[test]
    fn execution_dtype_has_seven_variants() {
        let all = [
            DType::F32,
            DType::F16,
            DType::U32,
            DType::I32,
            DType::Bool,
            DType::ComplexF32,
            DType::ComplexF16,
        ];
        for d in all {
            match d {
                DType::F32
                | DType::F16
                | DType::U32
                | DType::I32
                | DType::Bool
                | DType::ComplexF32
                | DType::ComplexF16 => {}
            }
        }
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert_eq!(all.len(), 7);
    }
}
