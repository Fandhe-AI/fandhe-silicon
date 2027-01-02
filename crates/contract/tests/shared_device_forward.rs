//! 分け合う device の値が、`Capabilities` と `Device` の全部の口を中の device に委ねることの試験（TASK-172 のポインタ）。
//!
//! 既定の本体を持つ口は、委ね忘れてもコンパイルが通るので、ソースの字句で照らす。device には触らない。

const SHARED: &str = include_str!("../src/shared_device.rs");

/// `source` に 1 つだけある `head` の行から、行頭の `}` までを返す。
fn block<'a>(source: &'a str, head: &str) -> &'a str {
    assert_eq!(source.matches(head).count(), 1, "{head}");
    let rest = &source[source.find(head).expect("head")..];
    &rest[..rest.find("\n}\n").expect("end of the block")]
}

/// `block` の直下で宣言された関数の名前と、次の関数の宣言までの字句。
fn functions(block: &str) -> Vec<(&str, &str)> {
    block
        .split("\n    fn ")
        .skip(1)
        .map(|text| {
            let end = text.find(['(', '<']).expect("the end of the name");
            (&text[..end], text)
        })
        .collect()
}

/// `declared` のうち、`forwarded` の中にちょうど 1 つ無いものと、中の device の同じ名前の口を呼ばないもの。
fn missing<'a>(declared: &'a str, forwarded: &str) -> Vec<&'a str> {
    let forwarded = functions(forwarded);
    functions(declared)
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| {
            let mut found = forwarded.iter().filter(|(own, _)| own == name);
            let reaches = found.next().is_some_and(|(_, text)| match *name {
                "destroy" => text.contains("Box::new(device).destroy()"),
                name => text.contains(&format!("self.inner.{name}(")),
            });
            !reaches || found.next().is_some()
        })
        .collect()
}

#[test]
fn every_declared_method_reaches_the_shared_device() {
    for (declared, head, name, least) in [
        (
            include_str!("../../core/src/capability.rs"),
            "pub trait Capabilities ",
            "Capabilities",
            9,
        ),
        (
            include_str!("../../core/src/device.rs"),
            "pub trait Device: ",
            "Device",
            21,
        ),
    ] {
        let declared = block(declared, head);
        assert!(functions(declared).len() >= least, "{name}");
        let forwarded = block(
            SHARED,
            &format!("impl<D: Device> {name} for SharedDevice<D> {{"),
        );
        assert_eq!(missing(declared, forwarded), Vec::<&str>::new(), "{name}");
    }
}

/// 口が無い・別の口を呼ぶ・2 つある合成の入力を拾う。
#[test]
fn a_method_that_is_not_forwarded_is_found() {
    let declared = "pub trait T {\n    fn a(&self);\n    fn b<U>(&self) {}\n    fn c(&self);\n    fn destroy(self);\n}\n";
    let good = "impl T {\n    fn a(&self) { self.inner.a() }\n    fn b<U>(&self) { self.inner.b() }\n    fn c(&self) { self.inner.c() }\n    fn destroy(self) { Box::new(device).destroy() }\n}\n";
    assert_eq!(missing(declared, good), Vec::<&str>::new());
    for (from, to, found) in [
        ("\n    fn b<U>(&self) { self.inner.b() }", "", "b"),
        ("self.inner.c()", "self.inner.a()", "c"),
        ("Box::new(device).destroy()", "drop(device)", "destroy"),
        (
            "\n    fn a(&self) { self.inner.a() }",
            "\n    fn a(&self) { self.inner.a() }\n    fn a(&self) { self.inner.a() }",
            "a",
        ),
    ] {
        let bad = good.replacen(from, to, 1);
        assert_ne!(bad, good);
        assert_eq!(missing(declared, &bad), [found]);
    }
}

/// Metal の分け合う値（macOS だけで組まれる）の、追加の列を作る口の転送（TASK-326 のポインタ）。
#[test]
fn the_shared_metal_device_forwards_create_queue() {
    assert!(shared_metal_device_impl().contains("self.inner.create_queue(descriptor)"));
}

/// 同じく、識別子の操作の転送（TASK-1417 のポインタ）。
#[test]
fn the_shared_metal_device_forwards_the_identifiers() {
    let body = shared_metal_device_impl();
    assert!(body.contains("self.inner.registry_entry_id()"));
    assert!(body.contains("self.inner.fingerprint()"));
}

/// 同じく、記録の状態を読む口の転送（TASK-1423 のポインタ）。
#[test]
fn the_shared_metal_device_forwards_the_trace_status() {
    assert!(shared_metal_device_impl().contains("self.inner.trace_status()"));
}

/// 同じく、行列の操作の口の転送と、呼び出しを数える包みの転送（TASK-2754 のポインタ）。
#[test]
fn the_other_wrappers_forward_the_matrix_port() {
    assert!(shared_metal_device_impl().contains("self.inner.matrices()"));
    let probe = block(
        include_str!("../src/dispatch_call_probe.rs"),
        "impl Device for CallProbe {",
    );
    assert!(probe.contains("self.inner.matrices()"));
}

/// `impl Device for SharedMetalDevice` のブロックの字句。
fn shared_metal_device_impl() -> &'static str {
    let source = include_str!("../src/backend_metal.rs");
    let head = "    impl Device for SharedMetalDevice {";
    assert_eq!(source.matches(head).count(), 1);
    let rest = &source[source.find(head).expect("head")..];
    &rest[..rest.find("\n    }\n").expect("end of the block")]
}
