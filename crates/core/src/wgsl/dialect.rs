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
#[derive(Clone)]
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
    /// `fma` は、その版が `fma` を持つか。
    Glsl {
        fma: bool,
    },
}

impl Dialect {
    /// GLSL か。
    pub(super) fn is_glsl(self) -> bool {
        matches!(self, Self::Glsl { .. })
    }

    /// 1 回の丸めの `fma` を持つか。
    pub(super) fn has_fma(self) -> bool {
        self != Self::Glsl { fma: false }
    }

    /// 32 ビットの符号なし整数の型。
    pub(super) fn unsigned(self) -> &'static str {
        match self {
            Self::CudaC | Self::Msl => "unsigned int",
            Self::Glsl { .. } => "uint",
        }
    }

    /// 後で書き換えない値の宣言の接頭辞。
    pub(super) fn constant(self) -> &'static str {
        match self {
            Self::CudaC | Self::Msl => "const ",
            // GLSL ES 3.10 の `const` は、実行時の値で初期化できない。
            Self::Glsl { .. } => "",
        }
    }

    /// 添字と長さの計算に使う型。CUDA C と MSL は 64 ビット、GLSL は 32 ビットの符号なし整数。
    pub(super) fn wide(self) -> &'static str {
        match self {
            Self::CudaC => "unsigned long long",
            Self::Msl => "unsigned long",
            Self::Glsl { .. } => "uint",
        }
    }

    /// [`Self::wide`] の型のリテラルの接尾辞。
    pub(super) fn suffix(self) -> &'static str {
        match self {
            Self::CudaC => "ull",
            Self::Msl => "ul",
            Self::Glsl { .. } => "u",
        }
    }

    /// 字句 `x` を型 `to` の値に変換する字句。
    pub(super) fn cast(self, to: Kind, x: &str) -> String {
        match self {
            Self::CudaC | Self::Msl => format!("({}){x}", to.spelled(self)),
            Self::Glsl { .. } => format!("{}({x})", to.spelled(self)),
        }
    }

    /// `i32` の値の字句。ビットの並びを `unsigned int` のリテラルで書いて変換する。
    pub(super) fn int_literal(self, value: i32) -> String {
        let bits = u32::from_ne_bytes(value.to_ne_bytes());
        self.cast(Kind::I32, &format!("{bits}u"))
    }

    /// まとまりの初期化の開きと閉じの字句。型の名前が要る言語（GLSL）は `None`。
    pub(super) fn brackets(self, form: Aggregate) -> Option<(&'static str, &'static str)> {
        match (self, form) {
            (Self::Glsl { .. }, _) => None,
            (_, Aggregate::Members) => Some(("{", "}")),
            (_, Aggregate::Elements) => Some(("{{", "}}")),
        }
    }

    /// `, ` で区切った字句 `list` から、まとまりの初期化の字句を作る。GLSL は `None`。
    pub(super) fn composite(self, form: Aggregate, list: &str) -> Option<String> {
        let (open, close) = self.brackets(form)?;
        Some(format!("{open}{list}{close}"))
    }

    /// 型 `ty` の宣言の初期値に置く、まとまりの 0 の字句。
    pub(super) fn empty(self, ty: &str) -> String {
        match self {
            Self::CudaC | Self::Msl => "{}".to_string(),
            Self::Glsl { .. } => zero_call(ty),
        }
    }

    /// 型 `ty` の、まとまりの 0 の値の字句。代入の右辺に置ける。
    pub(super) fn empty_value(self, ty: &str) -> String {
        match self {
            Self::CudaC | Self::Msl => format!("{ty}{{}}"),
            Self::Glsl { .. } => zero_call(ty),
        }
    }

    /// 型 `kind` の添字 `x` を [`Self::wide`] の型にする字句。整数でない型は `None`。
    ///
    /// `i32` の負の値は、配列の個数より小さくならない値になる。
    /// CUDA C と MSL は符号を保って広げ、GLSL は 32 ビットの最大値にする。
    pub(super) fn widened(self, kind: Kind, x: &str) -> Option<String> {
        let wide = self.wide();
        let signed = match self {
            Self::CudaC => "long long",
            Self::Msl => "long",
            Self::Glsl { .. } => {
                return match kind {
                    Kind::I32 => Some(format!("{x} < 0 ? {}u : uint({x})", u32::MAX)),
                    Kind::U32 => Some(x.to_string()),
                    Kind::F32 | Kind::Bool => None,
                };
            }
        };
        match kind {
            Kind::I32 => Some(format!("({wide})({signed}){x}")),
            Kind::U32 => Some(format!("({wide}){x}")),
            Kind::F32 | Kind::Bool => None,
        }
    }

    /// 繰り返しの残りの回数 `name` を、上限の値で宣言する文の並び。
    pub(super) fn counter_start(self, name: &str) -> Vec<String> {
        let (wide, suffix) = (self.wide(), self.suffix());
        match self {
            Self::CudaC | Self::Msl => vec![format!("{wide} {name} = {}{suffix};", u64::MAX)],
            // 64 ビットの整数が無いので、下の桁 `name` と上の桁 `<name>h` で数える。
            Self::Glsl { .. } => vec![
                format!("{wide} {name} = {}{suffix};", u32::MAX),
                format!("{wide} {name}h = {}{suffix};", u32::MAX),
            ],
        }
    }

    /// 残りの回数 `name` が尽きた条件。
    pub(super) fn counter_ended(self, name: &str) -> String {
        match self {
            Self::CudaC | Self::Msl => format!("{name} == 0{}", self.suffix()),
            Self::Glsl { .. } => format!("{name} == 0u && {name}h == 0u"),
        }
    }

    /// 残りの回数 `name` を 1 減らす文の並び。
    pub(super) fn counter_step(self, name: &str) -> Vec<String> {
        let low = format!("{name} = {name} - 1{};", self.suffix());
        match self {
            Self::CudaC | Self::Msl => vec![low],
            Self::Glsl { .. } => vec![format!("{name}h = {name}h - uint({name} == 0u);"), low],
        }
    }

    /// 道 `path` を読む式。メンバーの選択は 3 項の鎖にする（CUDA C と MSL では左辺にも置ける）。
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
            // 3 項の式は左辺に置けないので、選ぶメンバーの組ごとに分けて書く。
            Self::Glsl { .. } => branched_write(path, value),
        }
    }

    /// `float` の字句 `x` が NaN でない条件。
    pub(super) fn not_nan(self, x: &str) -> String {
        match self {
            Self::CudaC | Self::Msl => format!("{x} == {x}"),
            Self::Glsl { .. } => format!("!is_nan({x})"),
        }
    }

    /// 実行時の添字 `index` が足すバッファの中の位置の項。`stride` はバイトの間隔。
    pub(super) fn index_term(self, index: &str, stride: u32) -> Result<String, &'static str> {
        match self {
            Self::CudaC | Self::Msl => Ok(format!(" + {index} * {stride}{}", self.suffix())),
            Self::Glsl { .. } => Ok(format!(" + {index} * {}u", words(stride)?)),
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

    /// 割れる組の商。GLSL は負の値の丸めが決まらないので、`i32` は補助の関数で割る。
    pub(super) fn quotient(self, kind: Kind, a: &str, b: &str) -> String {
        match self {
            Self::Glsl { .. } if kind == Kind::I32 => format!("quotient({a}, {b})"),
            _ => format!("{a} / {b}"),
        }
    }

    /// 割れる組の余り。GLSL は負の値の `%` が決まらないので、`i32` は補助の関数で割る。
    pub(super) fn remainder(self, kind: Kind, a: &str, b: &str) -> String {
        match self {
            Self::Glsl { .. } if kind == Kind::I32 => format!("remainder({a}, {b})"),
            _ => format!("{a} % {b}"),
        }
    }

    /// `unsigned int` の字句 `x` のビットの並びを `float` にする字句。
    /// MSL の `as_type` は言語の演算子なので、`metal::` を付けない。
    pub(super) fn float_from_bits(self, x: &str) -> String {
        match self {
            Self::CudaC => format!("__uint_as_float({x})"),
            Self::Msl => format!("as_type<float>({x})"),
            Self::Glsl { .. } => format!("uintBitsToFloat({x})"),
        }
    }

    /// `float` の字句 `x` のビットの並びを `unsigned int` にする字句。`as_type` は `float_from_bits` と同じ。
    pub(super) fn float_to_bits(self, x: &str) -> String {
        match self {
            Self::CudaC => format!("__float_as_uint({x})"),
            Self::Msl => format!("as_type<unsigned int>({x})"),
            Self::Glsl { .. } => format!("floatBitsToUint({x})"),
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
            Self::Glsl { .. } => {
                let name = match name {
                    // 片方が NaN なら他方を返す補助の関数。組み込みの `min`・`max` は NaN の値が決まらない。
                    "fmin" => "lesser",
                    "fmax" => "greater",
                    "fabs" => "abs",
                    "rint" => "roundEven",
                    "rsqrt" => "inversesqrt",
                    other => other,
                };
                format!("{name}({arguments})")
            }
        }
    }

    /// バッファの先頭を指すバイトのポインタの型。ポインタの無い言語は `None`。
    pub(super) fn bytes(self) -> Option<&'static str> {
        match self {
            Self::CudaC => Some("unsigned char*"),
            Self::Msl => Some("device unsigned char*"),
            Self::Glsl { .. } => None,
        }
    }

    /// バッファの中の `ty` 1 つを指すポインタの型。ポインタの無い言語は `None`。
    fn pointer(self, ty: &str, read_only: bool) -> Option<String> {
        let qualifier = if read_only { "const " } else { "" };
        match self {
            Self::CudaC => Some(format!("{qualifier}{ty}*")),
            Self::Msl => Some(format!("{qualifier}device {ty}*")),
            Self::Glsl { .. } => None,
        }
    }

    /// バッファ `binding` のスカラー 1 つを読む式。
    ///
    /// 位置は、`offset`（バイト）と実行時の添字の項 `dynamic`（[`Self::index_term`] の並び）の和。
    /// `bool` はバッファに置けないので `Err`。
    pub(super) fn buffer_load(
        self,
        binding: u32,
        offset: u32,
        dynamic: &str,
        kind: Kind,
    ) -> Result<String, &'static str> {
        let access = self.buffer_access(binding, offset, dynamic, kind, true)?;
        Ok(match (self, kind) {
            (Self::Glsl { .. }, Kind::F32) => self.float_from_bits(&access),
            (Self::Glsl { .. }, Kind::I32) => self.cast(kind, &access),
            _ => access,
        })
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
        Ok(match (self, kind) {
            (Self::Glsl { .. }, Kind::F32) => {
                format!("{access} = {};", self.float_to_bits(value))
            }
            (Self::Glsl { .. }, Kind::I32) => {
                format!("{access} = {};", self.cast(Kind::U32, value))
            }
            _ => format!("{access} = {value};"),
        })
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
        Ok(match self.pointer(kind.spelled(self), read_only) {
            Some(pointer) => format!(
                "*({pointer})(b{binding} + {offset}{}{dynamic})",
                self.suffix()
            ),
            // `uint` の配列を語の番号で引く。
            None => format!("b{binding}[{}u{dynamic}]", words(offset)?),
        })
    }

    /// 呼び出し元の局所の変数への参照の型。
    pub(super) fn reference(self, ty: &str) -> String {
        match self {
            Self::CudaC => format!("{ty}&"),
            Self::Msl => format!("thread {ty}&"),
            Self::Glsl { .. } => format!("inout {ty}"),
        }
    }

    /// 利用者の関数の宣言の接頭辞。
    pub(super) fn function(self) -> &'static str {
        match self {
            Self::CudaC => "static __device__ ",
            Self::Msl => "static ",
            Self::Glsl { .. } => "",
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
            Self::Glsl { .. } => {
                let name = match input {
                    Input::WorkgroupId => "gl_WorkGroupID",
                    Input::LocalInvocationId => "gl_LocalInvocationID",
                    Input::NumWorkgroups => "gl_NumWorkGroups",
                    Input::GlobalInvocationId => "gl_GlobalInvocationID",
                    Input::LocalInvocationIndex => return None,
                };
                Some(format!("{name}.{axis}"))
            }
        }
    }

    /// `local_invocation_index` の式。
    pub(super) fn local_index(self) -> &'static str {
        match self {
            Self::CudaC => "threadIdx.x + blockDim.x * (threadIdx.y + blockDim.y * threadIdx.z)",
            Self::Msl => input_name(Input::LocalInvocationIndex),
            Self::Glsl { .. } => "gl_LocalInvocationIndex",
        }
    }
}

/// GLSL で、型 `T<番号>` の 0 の値を返す関数 `z<番号>` の呼び出し。
fn zero_call(ty: &str) -> String {
    format!("z{}()", ty.trim_start_matches('T'))
}

/// バイトの位置か間隔を `uint` の語の数にする。4 の倍数でなければ `Err`。
fn words(bytes: u32) -> Result<u32, &'static str> {
    if bytes.is_multiple_of(4) {
        Ok(bytes / 4)
    } else {
        Err(FAILED)
    }
}

/// `if`・`else if` で分けた、道 `path` への代入の行。選ぶメンバーの無い道は代入の 1 行。
fn branched_write(path: &[Segment], value: &str) -> Vec<String> {
    // (左辺の字句, その枝を選ぶ条件)
    let mut targets = vec![(String::new(), Vec::new())];
    for segment in path {
        match segment {
            Segment::Text(part) => targets.iter_mut().for_each(|(t, _)| t.push_str(part)),
            Segment::Member { index, last } => {
                targets = targets
                    .iter()
                    .flat_map(|(text, conditions): &(String, Vec<String>)| {
                        (0..=*last).map(move |position| {
                            let mut conditions = conditions.clone();
                            conditions.push(format!("{index} == {position}u"));
                            (format!("{text}.m{position}"), conditions)
                        })
                    })
                    .collect();
            }
        }
    }
    let mut lines = Vec::new();
    for (target, conditions) in targets {
        if conditions.is_empty() {
            return vec![format!("{target} = {value};")];
        }
        let head = if lines.is_empty() { "" } else { "} else " };
        lines.push(format!("{head}if ({}) {{", conditions.join(" && ")));
        lines.push(format!("  {target} = {value};"));
    }
    lines.push("}".to_string());
    lines
}
