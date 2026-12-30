//! 検証を通した compute の入口点を MSL の文字列にする（TASK-1627）。背後実装へは `__backend_translate_msl` と `__BACKEND_MSL_TRANSLATOR_VERSION` だけを渡す。
//!
//! 文と式の組み立ては `cuda_c`・`cuda_c_expr` と共通で、ここは入口の宣言と名前だけを持つ。
//! バッファの長さは、基盤が作る `unsigned long` の列を、WGSL が使わない番号の引数から読む。

use super::cuda_c::{FAILED, Translator, translate_as};
use super::cuda_c_expr::{Input, Kind};
use super::dialect::Dialect;
use super::validate_compute::ValidatedCompute;

/// 背後実装だけが使う。MSL への変換の版。`__backend_translate_msl` の出力が変わる変更で上げる。
#[doc(hidden)]
pub const __BACKEND_MSL_TRANSLATOR_VERSION: u64 = 1;

/// バッファの引数の番号の上限。
const MAX_BUFFER_INDEX: u32 = 30;

/// 番号が MSL のバッファの引数に使えないか、長さの列を置く番号が残っていない。
pub(super) const UNSUPPORTED_BINDINGS: &str = "buffer binding numbers are not supported";

/// 数字か `<列>x<行>` が続く形も、入口の名前にしない型の名前。
#[rustfmt::skip]
const TYPE_NAMES: &[&str] = &[
    "bool", "char", "uchar", "short", "ushort", "int", "uint", "long", "ulong",
    "half", "bfloat", "float", "packed_bool", "packed_char", "packed_uchar", "packed_short",
    "packed_ushort", "packed_int", "packed_uint", "packed_long", "packed_ulong", "packed_half",
    "packed_bfloat", "packed_float",
];

/// `cuda_c` の一覧に無い、MSL の語と型と名前空間の名前。
#[rustfmt::skip]
const RESERVED_NAMES: &[&str] = &[
    "kernel", "vertex", "fragment", "device", "constant", "thread", "threadgroup",
    "threadgroup_imageblock", "object_data", "ray_data", "metal", "simd", "as_type", "vec",
    "packed_vec", "matrix", "array", "sampler", "int8_t", "uint8_t", "int16_t", "uint16_t",
    "int32_t", "uint32_t", "int64_t", "uint64_t",
];

/// 変換の結果。
pub(super) struct MslSource {
    /// MSL のソース。
    pub(super) source: String,
    /// `source` に書いた入口の名前。
    pub(super) entry_point: String,
    /// バッファの長さの列を受ける引数の番号。storage のバッファが無ければ `None`。
    ///
    /// 列は、storage のバッファの番号の昇順に、束縛した範囲のバイト数を `unsigned long` で並べる。
    pub(super) lengths: Option<u32>,
}

/// 背後実装だけが使う。検証を通した入口点を MSL にし、ソース、ソースに書いた入口の名前、バッファの長さの列を受ける引数の番号を返す。
///
/// 列は、storage のバッファの番号の昇順に、束縛した範囲のバイト数を `unsigned long` で並べる。バッファが無ければ番号は `None`。
/// `bounds_checks` が `true` なら範囲の外の読みは 0、書きは捨て、`false` なら範囲の中へ寄せる。
/// 書けない語は、入力の綴りを含まない固定の句で断る。
#[doc(hidden)]
pub fn __backend_translate_msl(
    validated: &ValidatedCompute,
    bounds_checks: bool,
) -> Result<(String, String, Option<u32>), &'static str> {
    translate(validated, bounds_checks).map(|msl| (msl.source, msl.entry_point, msl.lengths))
}

/// 検証を通した入口点を、既定の上限で MSL にする。
pub(super) fn translate(
    validated: &ValidatedCompute,
    bounds_checks: bool,
) -> Result<MslSource, &'static str> {
    let lengths = lengths_index(&bindings(validated))?;
    let header = ["#include <metal_stdlib>".to_string()];
    let (source, entry_point) = translate_as(Dialect::Msl, &header, validated, bounds_checks)?;
    Ok(MslSource {
        source,
        entry_point,
        lengths,
    })
}

/// 入口点から届く storage のバッファの番号（昇順）。
fn bindings(validated: &ValidatedCompute) -> Vec<u32> {
    let buffers = validated.storage_buffers().iter();
    buffers.map(|b| b.binding.binding).collect()
}

/// 長さの列を受ける引数の番号。`used` に無い最も大きい番号で、`used` が空なら `None`。
fn lengths_index(used: &[u32]) -> Result<Option<u32>, &'static str> {
    if used.is_empty() {
        return Ok(None);
    }
    if used.iter().any(|n| *n > MAX_BUFFER_INDEX) {
        return Err(UNSUPPORTED_BINDINGS);
    }
    let free = (0..=MAX_BUFFER_INDEX).rev().find(|n| !used.contains(n));
    free.map(Some).ok_or(UNSUPPORTED_BINDINGS)
}

/// 入口の名前にしない綴り。小文字の無い名前は、ヘッダのマクロと重なりうるので使わない。
pub(super) fn reserved(name: &str) -> bool {
    let typed = |prefix: &&str| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit() || b == b'x'))
    };
    !name.bytes().any(|b| b.is_ascii_lowercase())
        || RESERVED_NAMES.contains(&name)
        || TYPE_NAMES.iter().any(typed)
}

/// 組み込み値を受ける仮引数の名前。
pub(super) fn input_name(input: Input) -> &'static str {
    match input {
        Input::WorkgroupId => "group",
        Input::LocalInvocationId => "local",
        Input::NumWorkgroups => "groups",
        Input::GlobalInvocationId => "global",
        Input::LocalInvocationIndex => "index",
    }
}

/// 組み込み値の仮引数の型と属性。
fn input_attribute(input: Input) -> (&'static str, &'static str) {
    match input {
        Input::WorkgroupId => ("metal::uint3", "threadgroup_position_in_grid"),
        Input::LocalInvocationId => ("metal::uint3", "thread_position_in_threadgroup"),
        Input::NumWorkgroups => ("metal::uint3", "threadgroups_per_grid"),
        Input::GlobalInvocationId => ("metal::uint3", "thread_position_in_grid"),
        Input::LocalInvocationIndex => ("unsigned int", "thread_index_in_threadgroup"),
    }
}

impl Translator<'_, '_> {
    /// 入口の宣言の行と、本体が使う `b<番号>`・`n<番号>` を用意する行。
    ///
    /// 仮引数は、バッファ `a<番号>`（番号の昇順）、長さの列、入口点が宣言した組み込み値の順。
    /// バッファの要素の型は、葉の型が 1 種類ならその型、混ざるなら `unsigned int`。
    pub(super) fn msl_signature(
        &mut self,
        name: &str,
        validated: &ValidatedCompute,
    ) -> Result<(), &'static str> {
        let used = bindings(validated);
        let mut parameters = Vec::new();
        for n in &used {
            self.step()?;
            // 入口点から届くバッファの番号は重ならないので、見つかるのは 1 つ。
            let buffer = self.buffers.values().find(|b| b.binding == *n);
            let leaf = self.single_leaf(&buffer.ok_or(FAILED)?.ty);
            let element = leaf.unwrap_or(Kind::U32).spelled(self.dialect);
            parameters.push(format!("device {element}* a{n} [[buffer({n})]]"));
        }
        if let Some(index) = lengths_index(&used)? {
            parameters.push(format!(
                "constant {}* lengths [[buffer({index})]]",
                self.dialect.wide()
            ));
        }
        for input in [
            Input::WorkgroupId,
            Input::LocalInvocationId,
            Input::NumWorkgroups,
            Input::GlobalInvocationId,
            Input::LocalInvocationIndex,
        ] {
            if self.inputs.values().any(|i| *i == input) {
                let (ty, attribute) = input_attribute(input);
                parameters.push(format!("{ty} {} [[{attribute}]]", input_name(input)));
            }
        }
        self.out
            .line(&format!("kernel void {name}({}) {{", parameters.join(", ")))?;
        let bytes = self.dialect.bytes().ok_or(FAILED)?;
        let wide = self.dialect.wide();
        for n in &used {
            self.out.line(&format!("  {bytes} b{n} = ({bytes})a{n};"))?;
        }
        for (position, n) in used.iter().enumerate() {
            self.out
                .line(&format!("  const {wide} n{n} = lengths[{position}];"))?;
        }
        Ok(())
    }
}
