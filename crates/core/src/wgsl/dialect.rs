//! 変換の出力の字句のうち、組み立てから分けて持つもの（TASK-1627・TASK-2657）。crate の中だけ。
//!
//! 文と式の組み立ては `cuda_c`・`cuda_c_expr` が持ち、言語で綴りが変わる所と、型の変換・初期化・読み書きの形をここから引く。

use super::cuda_c::FAILED;
use super::cuda_c_expr::{Input, Kind};
use super::msl::input_name;

/// まとまりの値の初期化の形。
#[derive(Clone, Copy)]
pub(super) enum Aggregate {
    /// メンバーの並び（構造体・ベクトル・行列）。
    Members,
    /// 配列の要素の並び。
    Elements,
}

/// 局所の `var` と `var<private>` の中の道の区切り。
pub(super) enum Segment {
    /// 名前・`.m0`・`.e[t1]` の字句。
    Text(String),
    /// 実行時の添字 `index` で、手前までの道のメンバー `m0`〜`m<last>` の 1 つを選ぶ。
    Member { index: String, last: u32 },
}

/// 出力の言語。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Dialect {
    CudaC,
    Msl,
}

impl Dialect {
    /// 32 ビットの符号なし整数の型。
    pub(super) fn unsigned(self) -> &'static str {
        match self {
            Self::CudaC | Self::Msl => "unsigned int",
        }
    }

    /// 後で書き換えない値の宣言の接頭辞。
    pub(super) fn constant(self) -> &'static str {
        match self {
            Self::CudaC | Self::Msl => "const ",
        }
    }

    /// 64 ビットの符号なし整数の型。
    pub(super) fn wide(self) -> &'static str {
        match self {
            Self::CudaC => "unsigned long long",
            Self::Msl => "unsigned long",
        }
    }

    /// 64 ビットの符号つき整数の型。
    fn signed_wide(self) -> &'static str {
        match self {
            Self::CudaC => "long long",
            Self::Msl => "long",
        }
    }

    /// 64 ビットの符号なし整数のリテラルの接尾辞。
    pub(super) fn suffix(self) -> &'static str {
        match self {
            Self::CudaC => "ull",
            Self::Msl => "ul",
        }
    }

    /// 字句 `x` を型 `to` の値に変換する字句。
    pub(super) fn cast(self, to: Kind, x: &str) -> String {
        format!("({}){x}", to.spelled(self))
    }

    /// `i32` の値の字句。ビットの並びを `unsigned int` のリテラルで書いて変換する。
    pub(super) fn int_literal(self, value: i32) -> String {
        let bits = u32::from_ne_bytes(value.to_ne_bytes());
        self.cast(Kind::I32, &format!("{bits}u"))
    }

    /// まとまりの初期化の開きと閉じの字句。
    pub(super) fn brackets(self, form: Aggregate) -> (&'static str, &'static str) {
        match form {
            Aggregate::Members => ("{", "}"),
            Aggregate::Elements => ("{{", "}}"),
        }
    }

    /// `, ` で区切った字句 `list` から、まとまりの初期化の字句を作る。
    pub(super) fn composite(self, form: Aggregate, list: &str) -> String {
        let (open, close) = self.brackets(form);
        format!("{open}{list}{close}")
    }

    /// 型 `ty` の宣言の初期値に置く、まとまりの 0 の字句。
    pub(super) fn empty(self, _ty: &str) -> String {
        match self {
            Self::CudaC | Self::Msl => "{}".to_string(),
        }
    }

    /// 型 `ty` の、まとまりの 0 の値の字句。代入の右辺に置ける。
    pub(super) fn empty_value(self, ty: &str) -> String {
        format!("{ty}{{}}")
    }

    /// 型 `kind` の字句 `x` を 64 ビットの符号なし整数に広げる字句。`i32` は符号を保つ。整数でない型は `None`。
    pub(super) fn widened(self, kind: Kind, x: &str) -> Option<String> {
        let wide = self.wide();
        match kind {
            Kind::I32 => Some(format!("({wide})({}){x}", self.signed_wide())),
            Kind::U32 => Some(format!("({wide}){x}")),
            Kind::F32 | Kind::Bool => None,
        }
    }

    /// 繰り返しの残りの回数 `name` を、上限の値で宣言する文の並び。
    pub(super) fn counter_start(self, name: &str) -> Vec<String> {
        let (wide, suffix) = (self.wide(), self.suffix());
        vec![format!("{wide} {name} = {}{suffix};", u64::MAX)]
    }

    /// 残りの回数 `name` が尽きた条件。
    pub(super) fn counter_ended(self, name: &str) -> String {
        format!("{name} == 0{}", self.suffix())
    }

    /// 残りの回数 `name` を 1 減らす文の並び。
    pub(super) fn counter_step(self, name: &str) -> Vec<String> {
        vec![format!("{name} = {name} - 1{};", self.suffix())]
    }

    /// 道 `path` を読む式。メンバーの選択は、左辺にも置ける 3 項の鎖にする。
    pub(super) fn named_read(self, path: &[Segment]) -> String {
        let mut text = String::new();
        for segment in path {
            match segment {
                Segment::Text(part) => text.push_str(part),
                Segment::Member { index, last } => {
                    let mut chain = String::from(self.chain_open());
                    for position in 0..*last {
                        chain.push_str(&self.chain_branch(index, position, &text));
                    }
                    chain.push_str(&self.chain_last(&text, *last));
                    text = chain;
                }
            }
        }
        text
    }

    /// 道 `path` へ `value` を書く文の並び。
    pub(super) fn named_write(self, path: &[Segment], value: &str) -> Vec<String> {
        match self {
            Self::CudaC | Self::Msl => vec![format!("{} = {value};", self.named_read(path))],
        }
    }

    /// `float` の字句 `x` が NaN でない条件。
    pub(super) fn not_nan(self, x: &str) -> String {
        match self {
            Self::CudaC | Self::Msl => format!("{x} == {x}"),
        }
    }

    /// 実行時の添字 `index` が足すバッファの中の位置の項。`stride` はバイトの間隔。
    pub(super) fn index_term(self, index: &str, stride: u32) -> Result<String, &'static str> {
        match self {
            Self::CudaC | Self::Msl => Ok(format!(" + {index} * {stride}{}", self.suffix())),
        }
    }

    /// 3 項の鎖の開き。
    pub(super) fn chain_open(self) -> &'static str {
        "("
    }

    /// 3 項の鎖のうち、`index` が `position` のときの枝。
    pub(super) fn chain_branch(self, index: &str, position: u32, path: &str) -> String {
        format!(
            "{index} == {position}{} ? {path}.m{position} : ",
            self.suffix()
        )
    }

    /// 3 項の鎖の最後の枝と閉じ。
    pub(super) fn chain_last(self, path: &str, last: u32) -> String {
        format!("{path}.m{last})")
    }

    /// `unsigned int` の字句 `x` のビットの並びを `float` にする字句。
    /// MSL の `as_type` は言語の演算子なので、`metal::` を付けない。
    pub(super) fn float_from_bits(self, x: &str) -> String {
        match self {
            Self::CudaC => format!("__uint_as_float({x})"),
            Self::Msl => format!("as_type<float>({x})"),
        }
    }

    /// `float` の字句 `x` のビットの並びを `unsigned int` にする字句。`as_type` は `float_from_bits` と同じ。
    pub(super) fn float_to_bits(self, x: &str) -> String {
        match self {
            Self::CudaC => format!("__float_as_uint({x})"),
            Self::Msl => format!("as_type<unsigned int>({x})"),
        }
    }

    /// `f32` の値の字句。
    pub(super) fn float_literal(self, value: f32) -> String {
        self.float_from_bits(&format!("0x{:08x}u", value.to_bits()))
    }

    /// 単精度の数学の関数 `name`（接尾辞の無い C の名前）の呼び出し。
    ///
    /// MSL は、速さを優先する版と値の違う関数を `metal::precise` の版で呼び、コンパイルの指定に依らせない。
    /// `min`・`max` にも `metal::precise` の名前がある。
    pub(super) fn math(self, name: &str, arguments: &str) -> String {
        match self {
            Self::CudaC => format!("{name}f({arguments})"),
            Self::Msl => match name {
                "fmin" => format!("metal::precise::min({arguments})"),
                "fmax" => format!("metal::precise::max({arguments})"),
                "fabs" | "floor" | "ceil" | "trunc" | "rint" | "fma" => {
                    format!("metal::{name}({arguments})")
                }
                _ => format!("metal::precise::{name}({arguments})"),
            },
        }
    }

    /// バッファの先頭を指すバイトのポインタの型。ポインタの無い言語は `None`。
    pub(super) fn bytes(self) -> Option<&'static str> {
        match self {
            Self::CudaC => Some("unsigned char*"),
            Self::Msl => Some("device unsigned char*"),
        }
    }

    /// バッファの中の `ty` 1 つを指すポインタの型。
    fn pointer(self, ty: &str, read_only: bool) -> String {
        let qualifier = if read_only { "const " } else { "" };
        match self {
            Self::CudaC => format!("{qualifier}{ty}*"),
            Self::Msl => format!("{qualifier}device {ty}*"),
        }
    }

    /// バッファ `binding` のスカラー 1 つを読む式。
    ///
    /// 位置はバイトで、`offset` と実行時の添字の項 `dynamic`（` + t0 * 4ull` の並び）の和。
    /// `bool` はバッファに置けないので `Err`。
    pub(super) fn buffer_load(
        self,
        binding: u32,
        offset: u32,
        dynamic: &str,
        kind: Kind,
    ) -> Result<String, &'static str> {
        self.buffer_access(binding, offset, dynamic, kind, true)
    }

    /// [`Self::buffer_load`] と同じ場所へ `value` を書く文。
    pub(super) fn buffer_store(
        self,
        binding: u32,
        offset: u32,
        dynamic: &str,
        kind: Kind,
        value: &str,
    ) -> Result<String, &'static str> {
        let access = self.buffer_access(binding, offset, dynamic, kind, false)?;
        Ok(format!("{access} = {value};"))
    }

    /// バッファのスカラー 1 つに触る字句。バッファに触る出力はここだけで作る。
    fn buffer_access(
        self,
        binding: u32,
        offset: u32,
        dynamic: &str,
        kind: Kind,
        read_only: bool,
    ) -> Result<String, &'static str> {
        if kind == Kind::Bool {
            return Err(FAILED);
        }
        Ok(format!(
            "*({})(b{binding} + {offset}{}{dynamic})",
            self.pointer(kind.spelled(self), read_only),
            self.suffix()
        ))
    }

    /// 呼び出し元の局所の変数への参照の型。
    pub(super) fn reference(self, ty: &str) -> String {
        match self {
            Self::CudaC => format!("{ty}&"),
            Self::Msl => format!("thread {ty}&"),
        }
    }

    /// 利用者の関数の宣言の接頭辞。
    pub(super) fn function(self) -> &'static str {
        match self {
            Self::CudaC => "static __device__ ",
            Self::Msl => "static ",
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
            Self::Msl if input == Input::LocalInvocationIndex => None,
            Self::Msl => Some(format!("{}.{axis}", input_name(input))),
        }
    }

    /// `local_invocation_index` の式。
    pub(super) fn local_index(self) -> &'static str {
        match self {
            Self::CudaC => "threadIdx.x + blockDim.x * (threadIdx.y + blockDim.y * threadIdx.z)",
            Self::Msl => input_name(Input::LocalInvocationIndex),
        }
    }
}
