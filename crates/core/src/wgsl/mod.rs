//! WGSL のソースの解析の置き場（TASK-1617）。feature `wgsl` の裏にある。
//!
//! [`span`] はソース上の範囲の型と、offset から行・列を求める部品を持つ。
//! [`error`] は構文の誤りの型、[`lexer`] は字句解析を持つ。
//! [`ast`] は指示・宣言・属性・型・式の構文木、[`parser`] はその解析を持つ。
//! [`parse_source`] は構文の誤りを位置つきの診断 1 件で返す入口、
//! [`artifact_rejected`] はその診断を `ContractError::ArtifactRejected` に写す。
//! [`enable_features`] は `enable` の名前に対応する機能の鍵、[`REQUIRES_NAMES`] は受け付ける `requires` の名前を持つ。
//! [`WgslScalar`]・[`AccessMode`]・[`AddressSpace`] は受理表の共有の型、[`EnabledExtensions`] は `enable` の名前の集合を持つ。
//! [`check_builtin_function`] は組み込み関数の名前と使われ方の組を受理表に照らす入口。
//! [`check_scalar_type`] などは宣言の型・アドレス空間・テクスチャ型を受理表に照らす入口。
//! [`HostLayout`] は整列と大きさの組み立て、[`check_host_layout`] はその値をアドレス空間に照らす入口。
//! [`check_builtin_value`]・[`check_interpolation`] は入口点の組み込み値と補間の使われ方を受理表に照らす入口。
//! [`check_source`]・[`check_unit`] は構文から `override` の宣言までを通す意味の検査の入口。
//! [`resolve_overrides`] は渡された定数と既定値から `override` の値を求める。
//! [`resolve_compute_entry`] は名前で指した compute の入口点を 1 つ選ぶ。[`ComputeEntry::overrides`] はそこから届く `override` の番号を返す。
//! [`resolve_workgroup_size`] は選んだ入口点の `@workgroup_size` を `override` を代入した後の値で返す。
//! [`resolve_override_expressions`] は選んだ入口点から届く `override` を使う式を、値を代入して評価する。
//! [`check_implicit_types`] は `frexp` の f16 の結果に暗に入る i16 を能力に照らす。
//! [`validate_compute`] は compute の入口点 1 つ分を検証し、通ったときだけ [`ValidatedCompute`] を返す。
//! [`ValidatedCompute::storage_buffers`] は届く storage のバッファごとの最小の大きさと整列（[`WgslBufferLayout`]）を返す。
//! [`resolve_render_entry`] は段（[`RenderStage`]）ごとに描画の入口点を 1 つ選び、[`RenderEntry`] を返す。
//! [`check_stage_interface`] は選んだ前段（頂点か mesh）の出力とフラグメントの入力を `@location` の番号ごとに突き合わせる。
//! [`validate_render_stage`] は描画の入口点 1 つ分を検証し、通ったときだけ [`ValidatedRenderStage`] を返す（TASK-2975）。
//! [`ValidatedCompute::immediate_size`] は届く `var<immediate>` の大きさ、[`check_immediate_size`] はそれを配置の大きさに照らす。
//! [`compile_diagnostics`] は compute の入口点 1 つ分を検証し、拒否の診断の一覧を返す（通れば空）。
//! `cuda_c`・`cuda_c_expr` は検証を通した compute の入口点を CUDA C の文字列にする（背後実装へは `__backend_translate_cuda_c_with_thread_bounds` だけを渡す。受けない文・式・型は断る）。
//! `msl` は同じ組み立てで MSL の文字列にする（背後実装へは `__backend_translate_msl` と `__BACKEND_MSL_TRANSLATOR_VERSION` だけを渡す）。`dialect` は、出力のうち組み立てから分けた字句を持つ。
//! `glsl` は同じ組み立てで GLSL の文字列にする（背後実装へは `__backend_translate_glsl` だけを渡す。TASK-2657）。
//! 外部依存を持たず、ファイル・環境変数・時刻・背後実装に触れない。

mod acceptance;
pub mod ast;
mod attributes;
mod builtin_function;
mod builtin_types;
mod builtin_types_resource;
mod check;
mod compile_diagnostics;
mod const_builtin;
mod const_eval;
mod cuda_c;
mod cuda_c_expr;
#[cfg(test)]
mod cuda_c_tests;
mod dialect;
mod entry;
mod entry_point;
pub mod error;
mod extensions;
mod glsl;
#[cfg(test)]
mod glsl_tests;
mod host_layout;
mod immediates;
mod implicit_types;
pub mod lexer;
mod msl;
#[cfg(test)]
mod msl_tests;
mod override_expressions;
mod override_values;
mod overrides;
pub mod parser;
mod program;
mod reachable;
mod render_entry;
mod resolve;
pub mod span;
mod stage_interface;
mod stage_io;
mod type_rules;
mod typecheck;
mod typecheck_stmt;
mod types;
#[cfg_attr(not(test), expect(dead_code))]
mod uniformity;
mod uniformity_coop;
mod uniformity_flow;
#[cfg_attr(not(test), expect(dead_code))]
mod validate;
mod validate_accept;
mod validate_builtin;
mod validate_compute;
mod validate_entry;
mod validate_flow;
mod validate_index;
#[cfg_attr(not(test), expect(dead_code))]
mod validate_layout;
mod validate_render;
#[cfg(test)]
mod validate_tests;
mod validate_types;
mod validate_uniformity;
mod validate_usage;
mod workgroup_size;

pub use acceptance::{AccessMode, AddressSpace, EnabledExtensions, WgslScalar};
pub use builtin_function::{
    BuiltinAcceptance, BuiltinCall, BuiltinOperand, CooperativeMatrixSize, check_atomic_type,
    check_builtin_function, check_cooperative_matrix_type, check_ray_struct_type,
};
pub use check::{
    CheckedModule, OverrideIndex, OverrideInfo, SemanticFailure, check_source, check_unit,
};
pub use compile_diagnostics::{compile_diagnostics, compile_diagnostics_for_slots};
#[doc(hidden)]
pub use cuda_c::{__BackendThreadBoundedCudaC, __backend_translate_cuda_c_with_thread_bounds};
pub use entry::{REJECTION_KIND, SyntaxFailure, artifact_rejected, parse_source};
pub use entry_point::{ComputeEntry, check_entry_point_name, resolve_compute_entry};
pub use extensions::{
    BindingArrayElement, BindingArrayVariable, REQUIRES_NAMES, binding_array_variables,
    check_language_extensions, enable_features,
};
#[doc(hidden)]
pub use glsl::__backend_translate_glsl;
pub use host_layout::{HostLayout, StructMember, check_host_layout};
pub use immediates::check_immediate_size;
pub use implicit_types::check_implicit_types;
#[doc(hidden)]
pub use msl::{__BACKEND_MSL_TRANSLATOR_VERSION, __backend_translate_msl};
pub use override_expressions::{OverrideEvaluation, resolve_override_expressions};
pub use override_values::{OverrideValue, resolve_overrides};
pub use render_entry::{RenderEntry, RenderStage, resolve_render_entry};
pub use stage_interface::check_stage_interface;
pub use stage_io::{
    BuiltinValueUse, Interpolation, InterpolationSampling, InterpolationUse, PlainType,
    StageIoDirection, StageIoType, check_builtin_value, check_interpolation,
};
pub use type_rules::{
    check_address_space, check_opaque_type, check_scalar_type, check_storage_texture_type,
    check_texture_type, storage_texel_format,
};
pub use validate::ValidationFailure;
pub use validate_compute::{
    ValidatedCompute, WgslBinding, WgslBufferLayout, WgslStorageBuffer, validate_compute,
    validate_compute_for_slots,
};
pub use validate_render::{ValidatedRenderStage, validate_render_stage};
pub use workgroup_size::resolve_workgroup_size;
