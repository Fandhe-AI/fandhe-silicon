//! 頂点バッファの配置の値の型と、配置の並びを照らす純粋関数の置き場（TASK-2211）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 背後実装の API は呼ばず、状態を持たない。

use std::collections::HashSet;

use super::VertexFormat;
use crate::error::ContractError;

/// [`VertexBufferLayout::array_stride`] の整列。バイト数。
pub const VERTEX_STRIDE_ALIGNMENT: u64 = 4;

/// 頂点バッファの読み出し位置を何ごとに進めるか。既定は `Vertex`。
/// 外の crate からは、ワイルドカードの腕の無い `match` は書けない。
///
/// ```
/// use fandhe_silicon_core::graphics::VertexStepMode;
/// assert_eq!(VertexStepMode::default(), VertexStepMode::Vertex);
/// ```
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::graphics::VertexStepMode;
/// fn f(m: VertexStepMode) -> u8 {
///     match m {
///         VertexStepMode::Vertex => 0,
///         VertexStepMode::Instance => 1,
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum VertexStepMode {
    /// 頂点ごと。
    #[default]
    Vertex,
    /// インスタンスごと。
    Instance,
}

/// 頂点の 1 属性の形式と置き場所。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VertexAttribute {
    /// 属性の形式。
    pub format: VertexFormat,
    /// 要素の先頭から属性の先頭までのバイト数。
    pub offset: u64,
    /// 頂点シェーダーの入力の場所の番号。
    pub shader_location: u32,
}

/// 頂点バッファ 1 本の配置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VertexBufferLayout<'a> {
    /// 隣り合う要素の間隔のバイト数。0 は、どの頂点・インスタンスも同じ要素を指す。
    pub array_stride: u64,
    /// 読み出し位置の進め方。
    pub step_mode: VertexStepMode,
    /// 1 要素の中の属性の並び。
    pub attributes: &'a [VertexAttribute],
}

/// [`validate_vertex_buffers`] が照らす上限。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VertexInputLimits {
    /// 頂点バッファの並びの長さの上限。
    pub max_vertex_buffers: u32,
    /// 属性の数の上限。`shader_location` はこの値より小さい。
    pub max_vertex_attributes: u32,
    /// `array_stride` の上限。`None` は上限が無い。
    pub max_array_stride: Option<u64>,
}

/// [`validate_vertex_buffers`] を通った配置 1 本の、読み出し位置の進み方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VertexStep {
    /// 配置の `array_stride`。
    pub stride: u64,
    /// 属性の終わり（`offset` とバイト長の和）の最大。属性が無ければ 0。
    pub last_stride: u64,
    /// 配置の `step_mode`。
    pub step_mode: VertexStepMode,
}

/// 頂点バッファの配置の並びを照らし、並びと同じ長さで、配置ごとの進み方を返す。
/// 並びの位置がスロットの番号で、`None` は空きのスロット。
///
/// 次の順に、1 つの規則を全部のスロットで照らしてから次へ進み、最初の 1 件で拒む。
///
/// 1. 並びの長さが `max_vertex_buffers` 以下。空きのスロットも数える。
/// 2. `array_stride` が [`VERTEX_STRIDE_ALIGNMENT`] の倍数（0 を含む）で、`max_array_stride` 以下。
/// 3. 属性の `offset` が、形式のバイト長と 4 の小さいほうの倍数。
/// 4. `offset` とバイト長の和があふれず、`array_stride` 以下。`array_stride` が 0 なら `max_array_stride` 以下。
/// 5. `shader_location` が `max_vertex_attributes` より小さい。
/// 6. `shader_location` が、全部のスロットを通して重ならない。
///
/// 5 と 6 により、属性の合計が `max_vertex_attributes` を超える並びは必ず拒まれる。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{
///     VertexAttribute, VertexBufferLayout, VertexFormat, VertexInputLimits, VertexStepMode,
///     validate_vertex_buffers,
/// };
/// let limits = VertexInputLimits {
///     max_vertex_buffers: 8,
///     max_vertex_attributes: 16,
///     max_array_stride: Some(2048),
/// };
/// let attributes = [
///     VertexAttribute { format: VertexFormat::Float32x3, offset: 0, shader_location: 0 },
///     VertexAttribute { format: VertexFormat::Unorm8x4, offset: 12, shader_location: 1 },
/// ];
/// let mut layout = VertexBufferLayout {
///     array_stride: 16,
///     step_mode: VertexStepMode::Vertex,
///     attributes: &attributes,
/// };
/// let steps = validate_vertex_buffers(&[None, Some(layout)], &limits).unwrap();
/// assert_eq!(steps[0], None);
/// assert_eq!(steps[1].map(|s| (s.stride, s.last_stride)), Some((16, 16)));
///
/// layout.array_stride = 18;
/// assert!(matches!(
///     validate_vertex_buffers(&[Some(layout)], &limits),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
///
/// # Errors
///
/// 上の規則のどれかに外れると `ContractError::InvalidArgument`。
pub fn validate_vertex_buffers(
    buffers: &[Option<VertexBufferLayout<'_>>],
    limits: &VertexInputLimits,
) -> Result<Vec<Option<VertexStep>>, ContractError> {
    if u32::try_from(buffers.len()).map_or(true, |len| len > limits.max_vertex_buffers) {
        return Err(ContractError::InvalidArgument(format!(
            "vertex buffer count {} exceeds the limit {}",
            buffers.len(),
            limits.max_vertex_buffers
        )));
    }
    for (slot, layout) in occupied(buffers) {
        check_stride(slot, layout.array_stride, limits.max_array_stride)?;
    }
    for (slot, attribute) in attributes(buffers) {
        let alignment = attribute.format.byte_size().min(4);
        if !attribute.offset.is_multiple_of(alignment) {
            return Err(ContractError::InvalidArgument(format!(
                "vertex attribute offset is not aligned: slot {slot}, location {}: {} is not a multiple of {alignment}",
                attribute.shader_location, attribute.offset
            )));
        }
    }
    let steps = buffers
        .iter()
        .enumerate()
        .map(|(slot, buffer)| {
            buffer
                .as_ref()
                .map(|layout| step_of(slot, layout, limits.max_array_stride))
                .transpose()
        })
        .collect::<Result<Vec<_>, _>>()?;
    for (slot, attribute) in attributes(buffers) {
        if attribute.shader_location >= limits.max_vertex_attributes {
            return Err(ContractError::InvalidArgument(format!(
                "vertex attribute location is out of range: slot {slot}, location {}: the limit is {}",
                attribute.shader_location, limits.max_vertex_attributes
            )));
        }
    }
    let mut seen = HashSet::new();
    for (slot, attribute) in attributes(buffers) {
        if !seen.insert(attribute.shader_location) {
            return Err(ContractError::InvalidArgument(format!(
                "vertex attribute location is used more than once: slot {slot}, location {}",
                attribute.shader_location
            )));
        }
    }
    Ok(steps)
}

/// 空きでないスロットを、番号と一緒に並べる。
fn occupied<'b, 'a>(
    buffers: &'b [Option<VertexBufferLayout<'a>>],
) -> impl Iterator<Item = (usize, &'b VertexBufferLayout<'a>)> {
    buffers
        .iter()
        .enumerate()
        .filter_map(|(slot, buffer)| buffer.as_ref().map(|layout| (slot, layout)))
}

/// 全部の属性を、スロットの番号と一緒に、スロットの順に並べる。
fn attributes<'b>(
    buffers: &'b [Option<VertexBufferLayout<'_>>],
) -> impl Iterator<Item = (usize, &'b VertexAttribute)> {
    occupied(buffers).flat_map(|(slot, layout)| layout.attributes.iter().map(move |a| (slot, a)))
}

/// 1 スロットの `array_stride` の整列と上限を照らす。
fn check_stride(slot: usize, stride: u64, max: Option<u64>) -> Result<(), ContractError> {
    if !stride.is_multiple_of(VERTEX_STRIDE_ALIGNMENT) {
        return Err(ContractError::InvalidArgument(format!(
            "vertex buffer array_stride is not aligned: slot {slot}: {stride} is not a multiple of {VERTEX_STRIDE_ALIGNMENT}"
        )));
    }
    if let Some(max) = max
        && stride > max
    {
        return Err(ContractError::InvalidArgument(format!(
            "vertex buffer array_stride exceeds the limit: slot {slot}: {stride} > {max}"
        )));
    }
    Ok(())
}

/// 1 スロットの属性の終わりを照らし、進み方を作る。
fn step_of(
    slot: usize,
    layout: &VertexBufferLayout<'_>,
    max_array_stride: Option<u64>,
) -> Result<VertexStep, ContractError> {
    let bound = match layout.array_stride {
        0 => max_array_stride.unwrap_or(u64::MAX),
        stride => stride,
    };
    let mut last_stride = 0;
    for attribute in layout.attributes {
        let end = attribute
            .offset
            .checked_add(attribute.format.byte_size())
            .filter(|end| *end <= bound)
            .ok_or_else(|| {
                ContractError::InvalidArgument(format!(
                    "vertex attribute does not fit in {bound} bytes: slot {slot}, location {}: offset {} + size {}",
                    attribute.shader_location,
                    attribute.offset,
                    attribute.format.byte_size()
                ))
            })?;
        last_stride = last_stride.max(end);
    }
    Ok(VertexStep {
        stride: layout.array_stride,
        last_stride,
        step_mode: layout.step_mode,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `match` に `_` の腕が無いので、値を足すとコンパイルが落ちて番号を足させる。
    #[test]
    fn step_mode_has_two_values() {
        let mut seen = [0usize; 2];
        for mode in [VertexStepMode::Vertex, VertexStepMode::Instance] {
            seen[match mode {
                VertexStepMode::Vertex => 0,
                VertexStepMode::Instance => 1,
            }] += 1;
        }
        assert_eq!(seen, [1; 2]);
    }
}
