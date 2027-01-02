//! immediates の必要量を配置の大きさに照らす道を、公開のパスだけで確かめる統合テスト（TASK-2042）。
//!
//! ソースの検証、必要量の読み取り、`check_immediate_size` の順に通す。
//! feature `wgsl` が要る。GPU も device も要らない。

use fandhe_silicon_core::binding::{PipelineLayout, PipelineLayoutDescriptor};
use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::feature_key::FEATURE_IMMEDIATES;
use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY};
use fandhe_silicon_core::value_key::ValueKey;
use fandhe_silicon_core::wgsl::{check_immediate_size, validate_compute};

const DEVICE: u64 = 7;

static LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: u64::MAX,
    max_dispatch_dims: [u32::MAX; 3],
    max_texture_size: u32::MAX,
};

/// `FEATURE_IMMEDIATES` には `immediates` を、ほかの機能には `S2` を返す能力。
struct Caps {
    immediates: CapabilityLevel,
}

const FULL: Caps = Caps {
    immediates: CapabilityLevel::S2,
};

impl Capabilities for Caps {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        if feature == FEATURE_IMMEDIATES {
            self.immediates
        } else {
            CapabilityLevel::S2
        }
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn query_value(&self, _: ValueKey) -> LimitValueQuery {
        LimitValueQuery::with_value(
            CapabilityLevel::S2,
            Some(CapabilityEvidence::RuntimeApi),
            LimitValue::Integer(1024),
        )
        .unwrap_or(UNLISTED_LIMIT_VALUE_QUERY)
    }
}

/// 入口点 `entry` を検証し、必要量を大きさ `layout_size` の配置に照らす。通れば必要量を返す。
fn check(
    source: &str,
    entry: &str,
    layout_size: u32,
    caps: &Caps,
    backend: BackendKind,
) -> Result<u32, ContractError> {
    let validated = validate_compute(source, entry, &[], &[], caps, backend)
        .map_err(|failure| failure.to_contract_error())?;
    let required = validated.immediate_size();
    let descriptor = PipelineLayoutDescriptor::new(&[], layout_size);
    let layout = PipelineLayout::__backend_new(DEVICE, &descriptor);
    check_immediate_size(required, layout.immediate_size())?;
    Ok(required)
}

/// `wgsl` の `ArtifactRejected` であることを照らし、`reason` を返す。
#[track_caller]
fn reason_of(result: Result<u32, ContractError>) -> String {
    match result {
        Err(ContractError::ArtifactRejected { kind, reason }) => {
            assert_eq!(kind, "wgsl");
            reason
        }
        other => panic!("expected ArtifactRejected, got {other:?}"),
    }
}

/// `a: u32` の後に詰め物が入り、大きさが 32 になる構造体を使う入口点 `main`。
const PADDED: &str = "struct S { a: u32, b: vec4f }\n\
    var<immediate> secret_name: S;\n\
    @compute @workgroup_size(1) fn main() { _ = secret_name.b; }";

// TASK-2042: 必要量ちょうど以上の配置は通り、届かない変数は数えない。
#[test]
fn layout_size_covers_the_required_size() {
    let backend = BackendKind::Vulkan;
    for layout_size in [32, 64] {
        assert_eq!(check(PADDED, "main", layout_size, &FULL, backend), Ok(32));
    }
    let unused = "var<immediate> a: vec4f;\n@compute @workgroup_size(1) fn main() {}";
    assert_eq!(check(unused, "main", 0, &FULL, backend), Ok(0));
    let two = "var<immediate> small: u32;\nvar<immediate> large: vec4f;\n\
        @compute @workgroup_size(1) fn x() { _ = small; }\n\
        @compute @workgroup_size(1) fn y() { _ = large; }";
    assert_eq!(check(two, "x", 4, &FULL, backend), Ok(4));
    assert_eq!(check(two, "y", 16, &FULL, backend), Ok(16));
    reason_of(check(two, "y", 4, &FULL, backend));
}

// TASK-2042: 足りない配置は断り、理由は 2 つの大きさを載せてソースの綴りを載せない。
#[test]
fn short_layout_is_rejected() {
    for layout_size in [28, 0] {
        let result = check(PADDED, "main", layout_size, &FULL, BackendKind::Vulkan);
        let reason = reason_of(result);
        assert!(reason.contains("32"), "{reason}");
        assert!(reason.contains(&layout_size.to_string()), "{reason}");
        assert!(!reason.contains("secret_name"), "{reason}");
    }
}

// TASK-2042: 通る入力も断る入力も、背後実装の種類で結果が変わらない。
#[test]
fn same_result_for_every_backend_kind() {
    let weak = Caps {
        immediates: CapabilityLevel::S1,
    };
    let two_used = "var<immediate> a: u32;\nvar<immediate> b: u32;\n\
        @compute @workgroup_size(1) fn main() { _ = a; _ = b; }";
    let run = |backend| {
        [
            check(PADDED, "main", 32, &FULL, backend),
            check(PADDED, "main", 28, &FULL, backend),
            check(PADDED, "main", 32, &weak, backend),
            check(two_used, "main", 32, &FULL, backend),
        ]
    };
    let expected = run(BackendKind::Metal);
    let [passed, short, insufficient, twice] = expected.clone();
    assert_eq!(passed, Ok(32));
    let reason = reason_of(short);
    assert!(reason.contains("28") && reason.contains("32"), "{reason}");
    let reason = reason_of(insufficient);
    assert!(reason.contains("IMMEDIATES"), "{reason}");
    let reason = reason_of(twice);
    assert!(reason.contains("more than one immediate"), "{reason}");
    for backend in [
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ] {
        assert_eq!(run(backend), expected, "{backend:?}");
    }
}
