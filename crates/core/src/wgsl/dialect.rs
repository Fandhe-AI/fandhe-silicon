//! 変換の出力の言語ごとに違う字句（TASK-1627）。crate の中だけ。
//!
//! 文と式の組み立ては `cuda_c`・`cuda_c_expr` が持ち、言語で綴りが変わる所だけをここから引く。

use super::cuda_c_expr::Input;

/// 出力の言語。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Dialect {
    CudaC,
}

impl Dialect {
    /// 64 ビットの符号なし整数の型。
    pub(super) fn wide(self) -> &'static str {
        match self {
            Self::CudaC => "unsigned long long",
        }
    }

    /// 64 ビットの符号つき整数の型。
    pub(super) fn signed_wide(self) -> &'static str {
        match self {
            Self::CudaC => "long long",
        }
    }

    /// 64 ビットの符号なし整数のリテラルの接尾辞。
    pub(super) fn suffix(self) -> &'static str {
        match self {
            Self::CudaC => "ull",
        }
    }

    /// `unsigned int` の字句 `x` のビットの並びを `float` にする字句。
    pub(super) fn float_from_bits(self, x: &str) -> String {
        match self {
            Self::CudaC => format!("__uint_as_float({x})"),
        }
    }

    /// `float` の字句 `x` のビットの並びを `unsigned int` にする字句。
    pub(super) fn float_to_bits(self, x: &str) -> String {
        match self {
            Self::CudaC => format!("__float_as_uint({x})"),
        }
    }

    /// `f32` の値の字句。
    pub(super) fn float_literal(self, value: f32) -> String {
        self.float_from_bits(&format!("0x{:08x}u", value.to_bits()))
    }

    /// 単精度の数学の関数 `name`（接尾辞の無い C の名前）の呼び出し。
    pub(super) fn math(self, name: &str, arguments: &str) -> String {
        match self {
            Self::CudaC => format!("{name}f({arguments})"),
        }
    }

    /// バッファの先頭を指すバイトのポインタの型。
    pub(super) fn bytes(self) -> &'static str {
        match self {
            Self::CudaC => "unsigned char*",
        }
    }

    /// バッファの中の `ty` 1 つを指すポインタの型。
    pub(super) fn pointer(self, ty: &str, read_only: bool) -> String {
        let qualifier = if read_only { "const " } else { "" };
        match self {
            Self::CudaC => format!("{qualifier}{ty}*"),
        }
    }

    /// 呼び出し元の局所の変数への参照の型。
    pub(super) fn reference(self, ty: &str) -> String {
        match self {
            Self::CudaC => format!("{ty}&"),
        }
    }

    /// 利用者の関数の宣言の頭。
    pub(super) fn function(self) -> &'static str {
        match self {
            Self::CudaC => "static __device__",
        }
    }

    /// ベクトルの組み込み値の成分 `axis`（`x`・`y`・`z`）の式。スカラーの組み込み値は `None`。
    pub(super) fn component(self, input: Input, axis: char) -> Option<String> {
        match self {
            Self::CudaC => Some(match input {
                Input::WorkgroupId => format!("blockIdx.{axis}"),
                Input::LocalInvocationId => format!("threadIdx.{axis}"),
                Input::NumWorkgroups => format!("gridDim.{axis}"),
                Input::GlobalInvocationId => {
                    format!("blockIdx.{axis} * blockDim.{axis} + threadIdx.{axis}")
                }
                Input::LocalInvocationIndex => return None,
            }),
        }
    }

    /// `local_invocation_index` の式。
    pub(super) fn local_index(self) -> &'static str {
        match self {
            Self::CudaC => "threadIdx.x + blockDim.x * (threadIdx.y + blockDim.y * threadIdx.z)",
        }
    }
}
