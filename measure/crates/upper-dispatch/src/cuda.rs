//! 配置と定数から CUDA の `CudaC` の最小のカーネルを組み立てる純粋な部分（TASK-2425）。
//!
//! 仮引数は配置の slot の昇順に 1 slot 1 つ。定数の slot は定数のバイト長の構造体、
//! それ以外はバッファのポインタ（8 バイト）。device・ファイル・環境変数には触らない。

use fandhe_silicon_core::dispatch_inputs::DispatchInput;
use fandhe_silicon_core::execution::PipelineInput;

/// 組み立てるカーネルの入口の関数名。
pub const CUDA_ENTRY_POINT: &str = "upper_dispatch";

/// バッファのポインタの仮引数の大きさ（バイト）。
pub const BUFFER_PARAM_BYTES: usize = 8;

/// カーネルの仮引数 1 つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CudaParam {
    /// バッファのポインタ。
    Buffer {
        /// 配置の slot。
        slot: u32,
    },
    /// 定数（値渡しの構造体）。
    Constant {
        /// 配置の slot。
        slot: u32,
        /// 定数のバイト長。
        bytes: usize,
    },
}

impl CudaParam {
    /// 配置の slot。
    #[must_use]
    pub fn slot(&self) -> u32 {
        match *self {
            Self::Buffer { slot } | Self::Constant { slot, .. } => slot,
        }
    }

    /// 仮引数の大きさ（バイト）。
    #[must_use]
    pub fn byte_size(&self) -> usize {
        match *self {
            Self::Buffer { .. } => BUFFER_PARAM_BYTES,
            Self::Constant { bytes, .. } => bytes,
        }
    }
}

/// カーネルを組み立てられない入力。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CudaKernelError {
    /// 長さ 0 の定数がある（大きさ 0 の構造体は作らない）。
    EmptyConstant {
        /// その定数の slot。
        slot: u32,
    },
}

/// 組み立てたカーネルのソースと仮引数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CudaKernel {
    params: Vec<CudaParam>,
    source: String,
}

impl CudaKernel {
    /// 入力の配置と定数からカーネルを組み立てる。
    ///
    /// - 仮引数: `layout_slots` を安定に昇順に並べ、重複した slot もその数だけ置く。
    ///   同じ slot の定数が複数あれば先頭のものを使う。
    /// - エラー: 長さ 0 の定数があるとき。
    pub fn new(input: &DispatchInput) -> Result<Self, CudaKernelError> {
        let mut slots: Vec<u32> = input.layout_slots.to_vec();
        slots.sort();
        let mut params = Vec::with_capacity(slots.len());
        for slot in slots {
            match input.constants.iter().find(|c| c.slot == slot) {
                Some(c) if c.bytes.is_empty() => {
                    return Err(CudaKernelError::EmptyConstant { slot });
                }
                Some(c) => params.push(CudaParam::Constant {
                    slot,
                    bytes: c.bytes.len(),
                }),
                None => params.push(CudaParam::Buffer { slot }),
            }
        }
        let source = render(&params);
        Ok(Self { params, source })
    }

    /// 仮引数の並び。
    #[must_use]
    pub fn params(&self) -> &[CudaParam] {
        &self.params
    }

    /// CUDA C のソース。
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// パイプラインの作成に渡す入力。
    #[must_use]
    pub fn pipeline_input(&self) -> PipelineInput<'_> {
        PipelineInput::CudaC {
            source: &self.source,
            entry_point: CUDA_ENTRY_POINT,
        }
    }
}

/// 仮引数の並びからソースを作る。入るのは位置の番号と長さの数値だけ。
fn render(params: &[CudaParam]) -> String {
    let mut out = String::new();
    for (i, p) in params.iter().enumerate() {
        if let CudaParam::Constant { bytes, .. } = p {
            out.push_str(&format!(
                "struct upper_dispatch_arg{i} {{ unsigned char bytes[{bytes}]; }};\n"
            ));
        }
    }
    let list: Vec<String> = params
        .iter()
        .enumerate()
        .map(|(i, p)| match p {
            CudaParam::Buffer { .. } => format!("void* p{i}"),
            CudaParam::Constant { .. } => format!("upper_dispatch_arg{i} p{i}"),
        })
        .collect();
    out.push_str(&format!(
        "extern \"C\" __global__ void {CUDA_ENTRY_POINT}({}) {{}}\n",
        list.join(", ")
    ));
    out
}
