//! 公開の入口 `check_source` だけを使う試験（TASK-1619）。`f32` から整数への変換と、検査を通る入力の範囲を見る。
//!
//! 定数式の範囲外の変換（抽象の整数から）は検査の段で位置つきに拒否され、浮動小数から整数への変換は境界の値に寄せる。実行時の値の変換は拒否されない。
//! feature `wgsl` が要る。GPU も device も要らない。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::wgsl::check_source;

/// 拒否の `reason` を返す。受理なら panic する。
fn reason_of(source: &str) -> String {
    match check_source(source) {
        Err(e) => match e.to_contract_error() {
            ContractError::ArtifactRejected { kind, reason } => {
                assert_eq!(kind, "wgsl");
                assert!(reason.len() <= 128, "{reason}");
                reason
            }
            other => panic!("unexpected {other:?}"),
        },
        Ok(_) => panic!("accepted: {source}"),
    }
}

// TASK-1619: 範囲外の定数の変換は、置き場が違っても位置つきの固定の句で拒否される。
#[test]
fn constant_conversions_out_of_range_are_rejected() {
    for source in [
        "const big = i32(3000000000);",
        "const neg = u32(-1);",
        "fn f() { const c = i32(10000000000); }",
        "fn f() -> u32 { return u32(-5); }\nconst unused = u32(-5);",
        "const n = u32(1000000000000);\nvar<private> a: array<u32, 4>;",
        "const v = vec2<i32>(10000000000, 0);",
        "fn f(x: u32) { switch x { case u32(-1): {} default: {} } }",
    ] {
        let reason = reason_of(source);
        let mut parts = reason.splitn(3, ':');
        assert!(parts.next().unwrap().parse::<u32>().is_ok(), "{reason}");
        assert!(parts.next().unwrap().parse::<u32>().is_ok(), "{reason}");
        assert!(!parts.next().unwrap().trim().is_empty(), "{reason}");
    }
}

// TASK-1619: 拒否の `reason` に入力の綴りを載せない。
#[test]
fn rejection_reason_has_no_spelling() {
    let reason = reason_of("const secret_name = i32(3000000000);");
    assert!(!reason.contains("secret_name"), "{reason}");
}

// TASK-1619: 同じ変換でも実行時の値に当てた入力は拒否されない。
#[test]
fn runtime_conversions_are_accepted() {
    for source in [
        "fn f() { let f = 3e9f; let i = i32(f); }",
        "fn f(p: f32) -> u32 { return u32(p); }",
        "fn f(p: f32) -> i32 { var v = p * 1e10; return i32(v); }",
        "var<private> g: f32;\nfn f() -> u32 { return u32(g); }",
        "fn f(p: vec2f) -> vec2<i32> { return vec2<i32>(p); }",
        "const ok = i32(3.5f);\nconst m = u32(255.9f);",
    ] {
        assert!(check_source(source).is_ok(), "{source}");
    }
}

// TASK-1619: `check_source` は、規則の違反になる入力のうち検査を通るものを拒否しない。
#[test]
fn rule_violating_inputs_pass_check_source() {
    for source in [
        "var<private> v: f16;",
        "var<private> a: atomic<u32>;",
        "fn h() -> f32 { return dpdx(1.0); }\n@compute @workgroup_size(1) fn c() { _ = h(); }",
        "@group(0) @binding(0) var<uniform> a: vec4f;\n@group(0) @binding(0) var<storage, read> b: array<u32>;\n@compute @workgroup_size(1) fn e() { _ = a; _ = b[0]; }",
        "fn h() { discard; }\n@compute @workgroup_size(1) fn c() { h(); }",
        "@fragment fn f(secret_name: vec4f) {}",
        "@compute @workgroup_size(1) fn c(@location(0) a: f32) {}",
        "enable wgpu_mesh_shader;\n@task @workgroup_size(1) fn t() -> @builtin(mesh_task_size) vec3u { return vec3u(); }",
        "enable wgpu_ray_tracing_pipeline;\nvar<private> g: f32;\n@miss @incoming_payload(g) fn r() {}",
    ] {
        assert!(check_source(source).is_ok(), "{source}");
    }
}

// ART-178
#[test]
fn runtime_indices_pass_check_source() {
    for source in [
        "fn f(i: u32) -> f32 { var a: array<f32, 4>; return a[i]; }",
        "fn f(i: u32, j: u32) -> f32 { var m: mat4x4f; return m[i][j]; }",
        "@group(0) @binding(0) var<storage, read_write> a: array<u32>;\nfn f(i: u32) { a[i] = a[i + 1u]; }",
        "var<workgroup> w: array<u32, 4>;\nvar<workgroup> s: array<u32, 64>;\n@compute @workgroup_size(64) fn c(@builtin(local_invocation_index) i: u32) { s[i] = w[i % 4u]; }",
    ] {
        assert!(check_source(source).is_ok(), "{source}");
    }
}

// ART-178
#[test]
fn runtime_division_by_zero_passes_check_source() {
    for source in [
        "fn f(a: i32, d: i32) -> i32 { return a / d; }",
        "fn f(a: u32, d: u32) -> u32 { return a % d; }",
        "var<private> d: u32;\nfn f(a: u32) -> u32 { return a / d; }",
        "fn f(a: u32, d: u32) -> u32 { var x = a; x /= d; x %= d; return x; }",
    ] {
        assert!(check_source(source).is_ok(), "{source}");
    }
}

// ART-178
#[test]
fn unbounded_loops_pass_check_source() {
    for source in [
        "fn f() { loop {} }",
        "fn f() { while true {} }",
        "fn f() { for (;;) {} }",
        "fn f() -> i32 { loop {} }",
        "fn f(n: u32) { var i = 0u; loop { i++; continuing { break if i >= n; } } }",
        "@compute @workgroup_size(1) fn c() { loop {} }",
    ] {
        assert!(check_source(source).is_ok(), "{source}");
    }
}

// TASK-1619: 資源・添字・ループ・組み込み関数を使う compute のモジュールと、描画のモジュールが通る。
#[test]
fn whole_modules_pass_check_source() {
    for source in [
        "struct Item { a: f32, b: u32 }\nstruct Tail { n: u32, data: array<u32> }\n\
        @group(0) @binding(0) var<storage, read> items: array<Item>;\n\
        @group(0) @binding(1) var<storage, read_write> tail: Tail;\n\
        @group(0) @binding(2) var<storage, read_write> counter: atomic<u32>;\n\
        var<workgroup> w: array<u32, 64>;\n\
        @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) g: vec3u, @builtin(local_invocation_index) l: u32) {\n\
            var i = g.x;\n\
            loop {\n\
                if i >= tail.n { break; }\n\
                tail.data[i] = tail.data[i] + u32(items[i].a) / max(items[i].b, 1u);\n\
                w[l] = tail.data[i];\n\
                _ = atomicAdd(&counter, 1u);\n\
                i += 64u;\n\
            }\n\
        }",
        "struct VOut { @builtin(position) pos: vec4f, @location(0) uv: vec2f }\n\
        @group(0) @binding(0) var tex: texture_2d<f32>;\n@group(0) @binding(1) var samp: sampler;\n\
        @vertex fn vs(@location(0) p: vec2f) -> VOut { var o: VOut; o.pos = vec4f(p, 0.0, 1.0); o.uv = p; return o; }\n\
        @fragment fn fs(v: VOut) -> @location(0) vec4f { return textureSample(tex, samp, v.uv) * dpdx(v.uv.x); }",
    ] {
        assert!(check_source(source).is_ok(), "{source}");
    }
}

mod validate_compute_public {
    use fandhe_silicon_core::capability::{
        BackendKind, Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
    };
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::execution::{
        FunctionConstantValue, PipelineConstant, PipelineConstantKey,
    };
    use fandhe_silicon_core::limit_value::{
        LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY,
    };
    use fandhe_silicon_core::value_key::{
        LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
        LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y, LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z, ValueKey,
    };
    use fandhe_silicon_core::wgsl::{WgslBinding, validate_compute};

    static LIMITS: LimitsTable = LimitsTable {
        max_buffer_bytes: u64::MAX,
        max_dispatch_dims: [u32::MAX; 3],
        max_texture_size: u32::MAX,
    };

    /// 段階と、4 つの上限の値（`None` は鍵なし）を設定できる能力。
    struct Caps {
        level: CapabilityLevel,
        values: [Option<LimitValue>; 4],
    }

    impl Caps {
        fn limits(x: u64, y: u64, z: u64, inv: u64) -> Self {
            Self {
                level: CapabilityLevel::S2,
                values: [
                    Some(LimitValue::Integer(x)),
                    Some(LimitValue::Integer(y)),
                    Some(LimitValue::Integer(z)),
                    Some(LimitValue::Integer(inv)),
                ],
            }
        }

        fn standard() -> Self {
            Self::limits(256, 256, 64, 256)
        }
    }

    impl Capabilities for Caps {
        fn query(&self, _feature: FeatureId) -> CapabilityLevel {
            self.level
        }

        fn limits(&self) -> &LimitsTable {
            &LIMITS
        }

        fn query_value(&self, key: ValueKey) -> LimitValueQuery {
            let slot = if key == LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X {
                0
            } else if key == LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Y {
                1
            } else if key == LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_Z {
                2
            } else if key == LIMIT_MAX_COMPUTE_INVOCATIONS_PER_WORKGROUP {
                3
            } else {
                return UNLISTED_LIMIT_VALUE_QUERY;
            };
            match self.values[slot] {
                Some(v) => LimitValueQuery::with_value(
                    CapabilityLevel::S2,
                    Some(CapabilityEvidence::RuntimeApi),
                    v,
                )
                .unwrap(),
                None => UNLISTED_LIMIT_VALUE_QUERY,
            }
        }
    }

    const B0: WgslBinding = WgslBinding::new(0, 0);

    fn run(source: &str, bindings: &[WgslBinding], caps: &Caps) -> Result<[u32; 3], ContractError> {
        validate_compute(source, "main", bindings, &[], caps, BackendKind::Vulkan)
            .map(|v| v.workgroup_size())
            .map_err(|f| f.to_contract_error())
    }

    /// 拒否の `(行:列, 句)`。`ArtifactRejected` 以外なら panic する。
    fn reject(result: Result<[u32; 3], ContractError>) -> (String, String) {
        match result {
            Err(ContractError::ArtifactRejected { kind, reason }) => {
                assert_eq!(kind, "wgsl");
                assert!(reason.len() <= 128, "{reason}");
                assert!(!reason.contains("secret_name"), "{reason}");
                match reason.split_once(": ") {
                    Some((place, phrase)) => (place.to_string(), phrase.to_string()),
                    None => (String::new(), reason),
                }
            }
            other => panic!("not rejected: {other:?}"),
        }
    }

    fn with_n(n: u32) -> [PipelineConstant<'static>; 1] {
        [PipelineConstant {
            key: PipelineConstantKey::Name("n"),
            value: FunctionConstantValue::U32(n),
        }]
    }

    // TASK-1619: 代入した値で添字を照らす。端は受理し、届かない関数は見ない。
    #[test]
    fn override_index_after_substitution() {
        let source = "override n: u32;\nvar<workgroup> a: array<u32, n>;\n\
            @compute @workgroup_size(1) fn main() { a[3] = 1u; }";
        let caps = Caps::standard();
        let go = |n| validate_compute(source, "main", &[], &with_n(n), &caps, BackendKind::Vulkan);
        assert!(go(4).is_ok());
        let (place, phrase) = reject(
            go(3)
                .map(|v| v.workgroup_size())
                .map_err(|f| f.to_contract_error()),
        );
        assert_eq!(place, "3:42");
        assert_eq!(phrase, "constant index is out of bounds");
        let unreached = "override n: u32;\nvar<workgroup> a: array<u32, n>;\n\
            fn other() { a[3] = 1u; }\n@compute @workgroup_size(1) fn main() { }";
        assert!(
            validate_compute(
                unreached,
                "main",
                &[],
                &with_n(3),
                &caps,
                BackendKind::Vulkan
            )
            .is_ok()
        );
    }

    // TASK-1619: 個数が override の workgroup 配列は、代入した後の大きさで照らす。
    #[test]
    fn override_layout_after_substitution() {
        let source = "override n: u32;\nvar<workgroup> t: array<vec4f, n>;\n\
            @compute @workgroup_size(1) fn main() { t[0] = vec4f(); }";
        let caps = Caps::standard();
        let go = |n| validate_compute(source, "main", &[], &with_n(n), &caps, BackendKind::Vulkan);
        assert!(go(8).is_ok());
        assert!(go(u32::MAX).is_err());
    }

    // TASK-1619: 届く var の束縛が集合に無いと拒否する。余分・重複・並びは効かない。
    #[test]
    fn bindings_set() {
        let source = "@group(0) @binding(0) var<storage, read_write> secret_name: array<u32>;\n\
            @group(1) @binding(2) var<uniform> u: vec4f;\n\
            @group(3) @binding(3) var<uniform> unused: vec4f;\n\
            @compute @workgroup_size(1) fn main() { secret_name[0] = 1u; _ = u; }";
        let caps = Caps::standard();
        let b12 = WgslBinding::new(1, 2);
        assert!(run(source, &[b12, B0], &caps).is_ok());
        assert!(run(source, &[B0, b12, B0, WgslBinding::new(9, 9)], &caps).is_ok());
        let (place, phrase) = reject(run(source, &[B0], &caps));
        assert_eq!(place, "2:1");
        assert_eq!(phrase, "resource binding is not in the provided set");
        assert!(run(source, &[], &caps).is_err());
    }

    // TASK-1619: 入口点の選び方の誤りの種類。
    #[test]
    fn entry_point_errors() {
        let source =
            "@compute @workgroup_size(1) fn main() {}\n@fragment fn frag() {}\nfn plain() {}";
        let caps = Caps::standard();
        let go = |name: &str, backend| {
            validate_compute(source, name, &[], &[], &caps, backend)
                .map_err(|f| f.to_contract_error())
        };
        for name in ["missing", "", "frag", "plain"] {
            assert!(
                matches!(
                    go(name, BackendKind::Vulkan),
                    Err(ContractError::ArtifactRejected { .. })
                ),
                "{name}"
            );
        }
        assert!(matches!(
            go("ma\0in", BackendKind::Vulkan),
            Err(ContractError::InvalidArgument(_))
        ));
        assert!(matches!(
            go("frag", BackendKind::Cuda),
            Err(ContractError::Unsupported { .. })
        ));
        assert!(go("main", BackendKind::Metal).is_ok());
    }

    // TASK-1619: 次元ごと・積・ちょうどの境目。
    #[test]
    fn workgroup_limits() {
        let caps = Caps::limits(8, 4, 2, 32);
        let src = |s: &str| format!("@compute @workgroup_size({s}) fn main() {{}}");
        assert_eq!(run(&src("8, 4, 1"), &[], &caps), Ok([8, 4, 1]));
        assert!(run(&src("9"), &[], &caps).is_err());
        assert!(run(&src("1, 5"), &[], &caps).is_err());
        assert!(run(&src("1, 1, 3"), &[], &caps).is_err());
        let (place, phrase) = reject(run(&src("8, 4, 2"), &[], &Caps::limits(8, 4, 2, 63)));
        assert_eq!(place, "1:10");
        assert_eq!(phrase, "workgroup size exceeds the device limit");
        assert!(run(&src("8, 4, 2"), &[], &Caps::limits(8, 4, 2, 64)).is_ok());
    }

    // TASK-1619: 鍵の値が無い・形が違うと拒否し、上限なしは受理する。
    #[test]
    fn limit_values_unavailable_or_unlimited() {
        let source = "@compute @workgroup_size(1) fn main() {}";
        for slot in 0..4 {
            let mut caps = Caps::standard();
            caps.values[slot] = None;
            let (_, phrase) = reject(run(source, &[], &caps));
            assert_eq!(phrase, "device limit value is unavailable");
            caps.values[slot] = Some(LimitValue::Float(1.0));
            assert!(run(source, &[], &caps).is_err());
        }
        let mut caps = Caps::standard();
        caps.values = [Some(LimitValue::Unlimited); 4];
        assert!(
            run(
                "@compute @workgroup_size(16384, 16384, 16384) fn main() {}",
                &[],
                &caps
            )
            .is_ok()
        );
        assert!(run("@compute @workgroup_size(1000) fn main() {}", &[], &caps).is_ok());
    }

    // TASK-1619: override で決まる大きさは代入した後の値で照らす。
    #[test]
    fn override_workgroup_size_is_limited() {
        let source = "override n: u32 = 1;\n@compute @workgroup_size(n) fn main() {}";
        let caps = Caps::standard();
        let go = |n| validate_compute(source, "main", &[], &with_n(n), &caps, BackendKind::Vulkan);
        assert_eq!(go(256).unwrap().workgroup_size(), [256, 1, 1]);
        assert!(go(257).is_err());
    }

    // TASK-1619: 能力が足りない拡張・型は、規則だけの検証を通っても拒否する。
    #[test]
    fn capability_gates() {
        let mut caps = Caps::standard();
        let f16 =
            "enable f16;\nvar<private> h: f16;\n@compute @workgroup_size(1) fn main() { _ = h; }";
        assert!(run(f16, &[], &caps).is_ok());
        caps.level = CapabilityLevel::S1;
        assert!(run(f16, &[], &caps).is_err());
        let frexp = "enable f16;\n@compute @workgroup_size(1) fn main() { _ = frexp(1h); }";
        assert!(run(frexp, &[], &caps).is_err());
        caps.level = CapabilityLevel::S2;
        assert!(run(frexp, &[], &caps).is_ok());
    }

    // TASK-1619: 規則の誤りは能力の不足より先に返り、構文の誤りは同じ句で返る。
    #[test]
    fn order_and_syntax() {
        let mut caps = Caps::standard();
        caps.level = CapabilityLevel::S1;
        let both = "enable f16;\nvar<private> h: f16;\n\
            @group(0) @binding(0) var<uniform> a: vec4f;\n@group(0) @binding(0) var<uniform> b: vec4f;\n\
            @compute @workgroup_size(1) fn main() { _ = a; _ = b; _ = h; }";
        let (_, phrase) = reject(run(both, &[B0], &caps));
        assert!(phrase.contains("@group and @binding"), "{phrase}");
        let (place, _) = reject(run("fn main( {", &[], &caps));
        assert!(!place.is_empty());
    }

    // TASK-1619: 結果の値は名前を Debug に出さない。
    #[test]
    fn result_value() {
        let caps = Caps::standard();
        let ok = validate_compute(
            "@compute @workgroup_size(2, 3) fn secret_name() {}",
            "secret_name",
            &[],
            &[],
            &caps,
            BackendKind::Vulkan,
        )
        .unwrap();
        assert_eq!(ok.entry_point(), "secret_name");
        assert_eq!(ok.workgroup_size(), [2, 3, 1]);
        assert!(!format!("{ok:?}").contains("secret_name"));
    }
}
