//! 検証を通した compute の入口点を GLSL の文字列にする（TASK-2657）。背後実装へは `__backend_translate_glsl` だけを渡す。
//!
//! 文と式の組み立ては `cuda_c`・`cuda_c_expr` と共通で、ここは版と番号の照らし、ソースの頭、束縛の表、型の 0 の関数を持つ。
//! 範囲の検査はいつも入り、入口は `main`。storage のバッファは `uint` の配列 1 つで、語の番号で引く。

use super::cuda_c::{FAILED, Shape, Translator, translate_as};
use super::cuda_c_expr::Kind;
use super::dialect::Dialect;
use super::msl::UNSUPPORTED_BINDINGS;
use super::types::{ArrayCount, Type};
use super::validate_compute::ValidatedCompute;

/// 受けない版。
const UNSUPPORTED_VERSION: &str = "shader language version is not supported";

/// デスクトップと ES の、受ける版の下限。
const MIN_DESKTOP_VERSION: u16 = 430;
const MIN_ES_VERSION: u16 = 310;
/// `fma` を持つ ES の版の下限。
const ES_FMA_VERSION: u16 = 320;

/// 利用者の綴りを含まない補助の関数。
pub(super) const HELPERS: &[&str] = &[
    "bool is_nan(float x) {",
    "  return (floatBitsToUint(x) & 0x7fffffffu) > 0x7f800000u;",
    "}",
    "float lesser(float a, float b) {",
    "  return is_nan(a) ? b : is_nan(b) ? a : a < b ? a : b;",
    "}",
    "float greater(float a, float b) {",
    "  return is_nan(a) ? b : is_nan(b) ? a : a > b ? a : b;",
    "}",
    "int quotient(int a, int b) {",
    "  uint x = a < 0 ? 0u - uint(a) : uint(a);",
    "  uint y = b < 0 ? 0u - uint(b) : uint(b);",
    "  uint q = x / y;",
    "  return int((a < 0) != (b < 0) ? 0u - q : q);",
    "}",
    "int remainder(int a, int b) {",
    "  uint x = a < 0 ? 0u - uint(a) : uint(a);",
    "  uint y = b < 0 ? 0u - uint(b) : uint(b);",
    "  uint r = x % y;",
    "  return int(a < 0 ? 0u - r : r);",
    "}",
];

/// ソースと、束縛ごとの表。表の 1 件は (`@binding`, ブロック名, 長さの変数名, 最小の大きさ, 整列)。
type Translated = (String, Vec<(u32, String, String, u64, u32)>);

/// 背後実装だけが使う。検証を通した入口点を GLSL にし、ソースと、`@binding` の昇順の束縛の表を返す。
///
/// - 引数: `version` は `#version` の値、`es` は GLSL ES か。`numbers` は (`@binding`, ソースに書く番号) で、ES だけで使う。
/// - 表: 1 件は (`@binding`, ブロック名, 長さの変数名, 最小の大きさ, 整列)。
/// - 呼び出し側の約束: 長さの変数に、束縛した範囲のバイト数を入れる。範囲の始まりをブロックの先頭に合わせる。
///   最小の大きさより小さい範囲と、整列の合わない位置は、処理の前に断る（固定の長さの配列の検査は長さの変数を見ない）。
/// - エラー: 受けない版（デスクトップ 430 未満・ES 310 未満）、ES で番号が無いか重なる、書けない語は、入力の綴りを含まない固定の句。
#[doc(hidden)]
pub fn __backend_translate_glsl(
    validated: &ValidatedCompute,
    version: u16,
    es: bool,
    numbers: &[(u32, u32)],
) -> Result<Translated, &'static str> {
    let lowest = if es {
        MIN_ES_VERSION
    } else {
        MIN_DESKTOP_VERSION
    };
    if version < lowest {
        return Err(UNSUPPORTED_VERSION);
    }
    let fma = !es || version >= ES_FMA_VERSION;

    let buffers = validated.storage_buffers();
    let written = if es {
        let mut written: Vec<u32> = Vec::with_capacity(buffers.len());
        for buffer in buffers {
            let binding = buffer.binding.binding;
            let mut matched = numbers.iter().filter(|(b, _)| *b == binding);
            match (matched.next(), matched.next()) {
                (Some(&(_, number)), None) if !written.contains(&number) => written.push(number),
                _ => return Err(UNSUPPORTED_BINDINGS),
            }
        }
        Some(written)
    } else {
        None
    };
    let mut table = Vec::with_capacity(buffers.len());
    for buffer in buffers {
        let binding = buffer.binding.binding;
        let layout = buffer.layout.ok_or(FAILED)?;
        table.push((
            binding,
            format!("B{binding}"),
            format!("n{binding}"),
            layout.min_size,
            layout.align,
        ));
    }

    let suffix = if es { " es" } else { "" };
    let mut header = vec![format!("#version {version}{suffix}")];
    if es {
        header.push("precision highp float;".to_string());
        header.push("precision highp int;".to_string());
    }
    let [x, y, z] = validated.workgroup_size();
    header.push(format!(
        "layout(local_size_x = {x}, local_size_y = {y}, local_size_z = {z}) in;"
    ));
    for (position, (binding, block, length, ..)) in table.iter().enumerate() {
        let number = match &written {
            Some(written) => format!(", binding = {}", written.get(position).ok_or(FAILED)?),
            None => String::new(),
        };
        header.push(format!(
            "layout(std430{number}) buffer {block} {{ uint b{binding}[]; }};"
        ));
        header.push(format!("uniform uint {length};"));
    }
    header.extend(HELPERS.iter().map(|line| (*line).to_string()));

    let (source, _) = translate_as(Dialect::Glsl { fma }, &header, validated, true)?;
    Ok((source, table))
}

impl Translator<'_, '_> {
    /// 型 `ty` のコンストラクタの字句。`list` はメンバーか要素を `, ` で区切った並び。
    pub(super) fn constructed(&mut self, ty: &Type, list: &str) -> Result<String, &'static str> {
        let name = self.type_name(ty)?;
        let Type::Array {
            element,
            count: ArrayCount::Fixed(count),
        } = ty
        else {
            return Ok(format!("{name}({list})"));
        };
        // 配列は、要素の配列 `e` を 1 つ持つ構造体。
        let element = self.type_name(element)?;
        Ok(format!("{name}({element}[{count}]({list}))"))
    }

    /// 型 `name` の 0 の値を返す関数 `z<番号>` を、型の宣言の後に出す。
    pub(super) fn zero_function(
        &mut self,
        name: &str,
        shape: &Shape<'_>,
    ) -> Result<(), &'static str> {
        let dialect = self.dialect;
        let zero = |ty: &str| {
            [Kind::F32, Kind::I32, Kind::U32, Kind::Bool]
                .into_iter()
                .find(|kind| kind.spelled(dialect) == ty)
                .map_or_else(|| dialect.empty(ty), |kind| kind.zero(dialect))
        };
        let call = dialect.empty(name);
        self.out.type_line(&format!("{name} {call} {{"))?;
        self.out.type_line(&format!("  {name} r;"))?;
        match shape {
            Shape::Members(types) => {
                for (position, ty) in (0u32..).zip(types.iter()) {
                    self.step()?;
                    self.out
                        .type_line(&format!("  r.m{position} = {};", zero(ty)))?;
                }
            }
            Shape::Elements { element, count } => {
                self.step()?;
                self.out
                    .type_line(&format!("  for (uint i = 0u; i < {count}u; i++) {{"))?;
                self.out
                    .type_line(&format!("    r.e[i] = {};", zero(element)))?;
                self.out.type_line("  }")?;
            }
        }
        self.out.type_line("  return r;")?;
        self.out.type_line("}")
    }
}
