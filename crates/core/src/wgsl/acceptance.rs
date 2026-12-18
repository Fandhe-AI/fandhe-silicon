//! 組み込み関数の受理表が共有する型（TASK-1624）。feature `wgsl` の裏。
//!
//! 数値型・アクセス・アドレス空間の型と、ソースの `enable` の名前の集合を持つ。
//! 状態を持たず、能力の問合せも受理の判定もしない。

use super::ast::{Directive, TranslationUnit};
use super::entry::artifact_rejected;
use super::extensions::{ENABLE_TABLE, is_printable_name};
use crate::compile_diagnostic::{CompileDiagnostic, DiagnosticLocation, DiagnosticSeverity};
use crate::error::ContractError;

/// WGSL の数値型（`bool` を含む）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WgslScalar {
    /// `bool`。
    Bool,
    /// `i32`。
    I32,
    /// `u32`。
    U32,
    /// `f32`。
    F32,
    /// `f16`。
    F16,
    /// `f64`。
    F64,
    /// `i16`。
    I16,
    /// `u16`。
    U16,
    /// `i64`。
    I64,
    /// `u64`。
    U64,
}

impl WgslScalar {
    /// WGSL の綴り。
    ///
    /// ```
    /// use fandhe_silicon_core::wgsl::WgslScalar;
    ///
    /// assert_eq!(WgslScalar::F16.name(), "f16");
    /// ```
    pub fn name(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::I32 => "i32",
            Self::U32 => "u32",
            Self::F32 => "f32",
            Self::F16 => "f16",
            Self::F64 => "f64",
            Self::I16 => "i16",
            Self::U16 => "u16",
            Self::I64 => "i64",
            Self::U64 => "u64",
        }
    }

    /// 綴りから数値型を引く。大文字と小文字を区別する完全一致で、表に無い名前は `None`。
    ///
    /// ```
    /// use fandhe_silicon_core::wgsl::WgslScalar;
    ///
    /// assert_eq!(WgslScalar::from_name("u32"), Some(WgslScalar::U32));
    /// assert_eq!(WgslScalar::from_name("U32"), None);
    /// ```
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "bool" => Self::Bool,
            "i32" => Self::I32,
            "u32" => Self::U32,
            "f32" => Self::F32,
            "f16" => Self::F16,
            "f64" => Self::F64,
            "i16" => Self::I16,
            "u16" => Self::U16,
            "i64" => Self::I64,
            "u64" => Self::U64,
            _ => return None,
        })
    }
}

/// ストレージのアクセス。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AccessMode {
    /// 読み出しだけ。
    Read,
    /// 書き込みだけ。
    Write,
    /// 読み書き。
    ReadWrite,
}

/// アドレス空間。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AddressSpace {
    /// `function`。
    Function,
    /// `private`。
    Private,
    /// `workgroup`。
    Workgroup,
    /// `uniform`。
    Uniform,
    /// `storage`（アクセスつき）。
    Storage(AccessMode),
    /// `immediate`。
    Immediate,
    /// `task_payload`。
    TaskPayload,
    /// `ray_payload`。
    RayPayload,
    /// `incoming_ray_payload`。
    IncomingRayPayload,
}

impl AddressSpace {
    /// WGSL の綴り。`Storage` はアクセスに依らず `storage`。
    ///
    /// ```
    /// use fandhe_silicon_core::wgsl::{AccessMode, AddressSpace};
    ///
    /// assert_eq!(AddressSpace::Storage(AccessMode::Read).name(), "storage");
    /// ```
    pub fn name(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Private => "private",
            Self::Workgroup => "workgroup",
            Self::Uniform => "uniform",
            Self::Storage(_) => "storage",
            Self::Immediate => "immediate",
            Self::TaskPayload => "task_payload",
            Self::RayPayload => "ray_payload",
            Self::IncomingRayPayload => "incoming_ray_payload",
        }
    }

    /// 綴りとアクセスからアドレス空間を引く。大文字と小文字を区別する完全一致。
    ///
    /// `storage` はアクセスが無ければ `Read`、あればそのアクセスを持つ。
    /// `storage` のほかの綴りにアクセスがあるとき、表に無い綴りのときは `None`。
    ///
    /// ```
    /// use fandhe_silicon_core::wgsl::{AccessMode, AddressSpace};
    ///
    /// assert_eq!(
    ///     AddressSpace::from_name("storage", None),
    ///     Some(AddressSpace::Storage(AccessMode::Read))
    /// );
    /// assert_eq!(AddressSpace::from_name("uniform", Some(AccessMode::Read)), None);
    /// ```
    pub fn from_name(name: &str, access: Option<AccessMode>) -> Option<Self> {
        if name == "storage" {
            return Some(Self::Storage(access.unwrap_or(AccessMode::Read)));
        }
        if access.is_some() {
            return None;
        }
        Some(match name {
            "function" => Self::Function,
            "private" => Self::Private,
            "workgroup" => Self::Workgroup,
            "uniform" => Self::Uniform,
            "immediate" => Self::Immediate,
            "task_payload" => Self::TaskPayload,
            "ray_payload" => Self::RayPayload,
            "incoming_ray_payload" => Self::IncomingRayPayload,
            _ => return None,
        })
    }
}

/// `enable` の名前の数。添字がビットの位置で、並びは `extensions` の表と同じ。
const ENABLE_COUNT: usize = ENABLE_TABLE.len();

const _: () = assert!(ENABLE_COUNT <= 16);

fn enable_bit(name: &str) -> Option<u16> {
    let index = ENABLE_TABLE.iter().position(|(n, _)| *n == name)?;
    Some(1u16 << index)
}

/// ソースの `enable` の名前の集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EnabledExtensions(u16);

impl EnabledExtensions {
    /// 翻訳単位の `enable` の名前を集める。表に無い名前は入れない。
    ///
    /// 宣言を集めるだけで、能力には照らさない（照らすのは `check_language_extensions`）。
    /// `source` は `unit` を作ったものを渡す。panic しない。
    ///
    /// ```
    /// use fandhe_silicon_core::wgsl::{EnabledExtensions, parse_source};
    ///
    /// let source = "enable f16;";
    /// let unit = parse_source(source).unwrap();
    /// let set = EnabledExtensions::from_unit(&unit, source);
    /// assert!(set.contains("f16"));
    /// assert!(!set.contains("subgroups"));
    /// ```
    pub fn from_unit(unit: &TranslationUnit, source: &str) -> Self {
        let mut bits = 0u16;
        for directive in &unit.directives {
            if let Directive::Enable(list) = directive {
                for ident in &list.names {
                    if let Some(bit) = ident.text(source).and_then(enable_bit) {
                        bits |= bit;
                    }
                }
            }
        }
        Self(bits)
    }

    /// 名前が集合にあるか。大文字と小文字を区別する完全一致で、表に無い名前は偽。
    pub fn contains(&self, name: &str) -> bool {
        enable_bit(name).is_some_and(|bit| self.0 & bit != 0)
    }
}

/// 規則の違反の名前。拒否の文言に載る綴りは固定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    /// 語を含む関数が届くステージ。
    Stage,
    /// 引数の種別・数値型。
    Operand,
    /// アドレス空間。
    AddressSpace,
    /// 定数式の文脈。
    ConstExpression,
    /// アクセス。
    AccessMode,
    /// 協調行列の形。
    MatrixShape,
    /// 型の組み立ての入力。
    Type,
    /// メモリレイアウト。
    Layout,
    /// 入出力の向き。
    Direction,
    /// ワークグループの大きさ。
    WorkgroupSize,
    /// task からの受け渡し。
    TaskPayload,
    /// 補間の組。
    Interpolation,
}

impl Rule {
    /// 文言に載せる綴り。
    fn name(self) -> &'static str {
        match self {
            Self::Stage => "stage",
            Self::Operand => "operand",
            Self::AddressSpace => "address space",
            Self::ConstExpression => "const expression",
            Self::AccessMode => "access mode",
            Self::MatrixShape => "matrix shape",
            Self::Type => "type",
            Self::Layout => "layout",
            Self::Direction => "direction",
            Self::WorkgroupSize => "workgroup size",
            Self::TaskPayload => "task payload",
            Self::Interpolation => "interpolation",
        }
    }
}

/// 重大度 `Error` の拒否を作る。位置があるときだけ付ける。
fn rejection(message: String, location: Option<DiagnosticLocation>) -> ContractError {
    let diagnostic = CompileDiagnostic::new(DiagnosticSeverity::Error, message);
    let diagnostic = match location {
        Some(l) => diagnostic.with_location(l),
        None => diagnostic,
    };
    artifact_rejected(&diagnostic)
}

/// 規則の違反の拒否。`word` は表の綴りを渡す。
pub(super) fn rule_violation(
    word: &'static str,
    rule: Rule,
    location: Option<DiagnosticLocation>,
) -> ContractError {
    rejection(
        format!("language rule not satisfied: {word}: {}", rule.name()),
        location,
    )
}

/// 宣言が無い拒否。`names` は表の綴りで、どれか 1 つでよいときは ` or ` でつなぐ。
pub(super) fn missing_declaration(
    word: &'static str,
    names: &[&'static str],
    location: Option<DiagnosticLocation>,
) -> ContractError {
    rejection(
        format!(
            "language rule not satisfied: {word}: enable {}",
            names.join(" or ")
        ),
        location,
    )
}

/// 能力の不足の拒否。`seen` は `<機能>=<段階>` を `, ` でつないだもの。
pub(super) fn capability_insufficient(
    word: &str,
    seen: &str,
    location: Option<DiagnosticLocation>,
) -> ContractError {
    rejection(
        format!("language item not supported by device: {word}: {seen}"),
        location,
    )
}

/// どの組でも拒む語の拒否。`word` は表の綴りを渡す。
pub(super) fn not_accepted(
    word: &'static str,
    location: Option<DiagnosticLocation>,
) -> ContractError {
    rejection(format!("language item not accepted: {word}"), location)
}

/// 表に無い名前の拒否。載せられない名前は綴りを出さずバイト数だけを出す。
pub(super) fn not_recognized(name: &str, location: Option<DiagnosticLocation>) -> ContractError {
    let message = if is_printable_name(name) {
        format!("language item not recognized: {name}")
    } else {
        format!("language item not recognized: {} bytes", name.len())
    };
    rejection(message, location)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wgsl::{enable_features, parse_source};

    fn set(source: &str) -> EnabledExtensions {
        let unit = parse_source(source).unwrap();
        EnabledExtensions::from_unit(&unit, source)
    }

    // TASK-1624
    #[test]
    fn scalar_names_round_trip() {
        let table = [
            (WgslScalar::Bool, "bool"),
            (WgslScalar::I32, "i32"),
            (WgslScalar::U32, "u32"),
            (WgslScalar::F32, "f32"),
            (WgslScalar::F16, "f16"),
            (WgslScalar::F64, "f64"),
            (WgslScalar::I16, "i16"),
            (WgslScalar::U16, "u16"),
            (WgslScalar::I64, "i64"),
            (WgslScalar::U64, "u64"),
        ];
        for (scalar, name) in table {
            assert_eq!(scalar.name(), name);
            assert_eq!(WgslScalar::from_name(name), Some(scalar));
        }
    }

    // TASK-1624
    #[test]
    fn scalar_unknown_names_are_none() {
        for name in ["", "F32", "Bool", "f8", "vec2"] {
            assert_eq!(WgslScalar::from_name(name), None);
        }
    }

    // TASK-1624
    #[test]
    fn address_space_names() {
        let table = [
            (AddressSpace::Function, "function"),
            (AddressSpace::Private, "private"),
            (AddressSpace::Workgroup, "workgroup"),
            (AddressSpace::Uniform, "uniform"),
            (AddressSpace::Immediate, "immediate"),
            (AddressSpace::TaskPayload, "task_payload"),
            (AddressSpace::RayPayload, "ray_payload"),
            (AddressSpace::IncomingRayPayload, "incoming_ray_payload"),
        ];
        for (space, name) in table {
            assert_eq!(space.name(), name);
        }
        for mode in [AccessMode::Read, AccessMode::Write, AccessMode::ReadWrite] {
            assert_eq!(AddressSpace::Storage(mode).name(), "storage");
        }
    }

    // TASK-1625
    #[test]
    fn address_space_from_name_round_trips() {
        let plain = [
            AddressSpace::Function,
            AddressSpace::Private,
            AddressSpace::Workgroup,
            AddressSpace::Uniform,
            AddressSpace::Immediate,
            AddressSpace::TaskPayload,
            AddressSpace::RayPayload,
            AddressSpace::IncomingRayPayload,
        ];
        for space in plain {
            assert_eq!(AddressSpace::from_name(space.name(), None), Some(space));
            assert_eq!(
                AddressSpace::from_name(space.name(), Some(AccessMode::Read)),
                None
            );
        }
        assert_eq!(
            AddressSpace::from_name("storage", None),
            Some(AddressSpace::Storage(AccessMode::Read))
        );
        for mode in [AccessMode::Read, AccessMode::Write, AccessMode::ReadWrite] {
            assert_eq!(
                AddressSpace::from_name("storage", Some(mode)),
                Some(AddressSpace::Storage(mode))
            );
        }
        for name in ["", "Storage", "Uniform", "handle", "storage "] {
            assert_eq!(AddressSpace::from_name(name, None), None, "{name:?}");
        }
    }

    // TASK-1624
    #[test]
    fn enable_table_matches_features() {
        assert_eq!(ENABLE_COUNT, 14);
        for (i, (name, features)) in ENABLE_TABLE.iter().enumerate() {
            assert!(enable_features(name).is_some(), "{name}");
            assert_eq!(enable_features(name), Some(*features), "{name}");
            assert!(!ENABLE_TABLE[..i].iter().any(|(n, _)| n == name), "{name}");
        }
    }

    // TASK-1624
    #[test]
    fn each_name_sets_only_itself() {
        for (name, _) in ENABLE_TABLE {
            let s = set(&format!("enable {name};"));
            for (other, _) in ENABLE_TABLE {
                assert_eq!(s.contains(other), other == name, "{name} {other}");
            }
        }
    }

    // TASK-1624
    #[test]
    fn split_directives_and_lists_agree() {
        let split = set("enable f16; enable subgroups;");
        assert!(split.contains("f16"));
        assert!(split.contains("subgroups"));
        assert_eq!(split, set("enable f16, subgroups;"));
    }

    // TASK-1624
    #[test]
    fn repeated_name_is_idempotent() {
        assert_eq!(set("enable f16; enable f16;"), set("enable f16;"));
    }

    // TASK-1624
    #[test]
    fn unknown_name_is_ignored() {
        let s = set("enable no_such, f16;");
        assert!(!s.contains("no_such"));
        assert!(s.contains("f16"));
    }

    // TASK-1624
    #[test]
    fn contains_is_exact_match() {
        let s = set("enable f16;");
        assert!(s.contains("f16"));
        for name in ["F16", "", "f16 "] {
            assert!(!s.contains(name), "{name:?}");
        }
    }

    // TASK-1624
    #[test]
    fn requires_is_not_collected() {
        let s = set("requires pointer_composite_access;");
        assert_eq!(s, EnabledExtensions::default());
    }

    // TASK-1624
    #[test]
    fn empty_source_is_default() {
        assert_eq!(set(""), EnabledExtensions::default());
    }

    // TASK-1624
    #[test]
    fn mismatched_source_does_not_panic() {
        let unit = parse_source("enable f16;").unwrap();
        for source in ["", "en", "あいうえおかきくけこ"] {
            let s = EnabledExtensions::from_unit(&unit, source);
            assert!(!s.contains("f16"), "{source:?}");
        }
    }
}
