//! `Device::lost_generation` と `Device::lost_notify` の上書きの漏れを、製品のソースの字句で照らす試験
//! （TASK-920・TASK-2397 のポインタ）。
//!
//! 既定の本体（`None`）を持つ口は、上書きを忘れてもコンパイルが通る。背後実装と、ほかの device を包む型の
//! `impl` を名指しで照らし、名指ししていない `impl` が増えたら落とす。device には触らない。

use std::path::Path;

/// 中の device の値を渡す型の本体。
const FORWARD: &str = "self.inner.lost_generation()";
/// 記録済みの状態を、印、世代の順に読む背後実装の本体。
const FLAG: &str = "self.lost.is_lost().then(|| self.current_generation())";

/// 製品の `impl`。ファイル（`crates/` からの相対）、型、本体に在るべき字句。
const PRODUCT: [(&str, &str, &str); 10] = [
    ("contract/src/backend_cuda.rs", "CudaDevice", FLAG),
    (
        "contract/src/backend_gl/device.rs",
        "GlDevice",
        "self.lost.get().is_some().then(|| self.generation())",
    ),
    ("contract/src/backend_metal.rs", "MetalDevice", FLAG),
    (
        "contract/src/backend_metal.rs",
        "SharedMetalDevice",
        FORWARD,
    ),
    ("contract/src/backend_vulkan.rs", "VulkanDevice", FLAG),
    ("contract/src/dispatch_call_probe.rs", "CallProbe", FORWARD),
    ("contract/src/shared_device.rs", "SharedDevice<D>", FORWARD),
    ("core/src/scoped_device.rs", "ScopedDevice", FORWARD),
    ("core/src/stub_device.rs", "StubDevice", "None"),
    ("core/src/validation_layer.rs", "ValidationLayer", FORWARD),
];

/// `lost_notify` を中の device へ渡す型。[`PRODUCT`] のほかの型は上書きせず、既定の `None` を返す。
const NOTIFY_FORWARDING: [&str; 5] = [
    "SharedMetalDevice",
    "CallProbe",
    "SharedDevice<D>",
    "ScopedDevice",
    "ValidationLayer",
];

/// `src` の中の試験と文書の例だけが持つ型。上書きを求めない。
const TEST_ONLY: [&str; 9] = [
    "Bare",
    "Counted",
    "HostDevice",
    "MockDevice",
    "NotMetal",
    "Probe",
    "QueryDevice",
    "Counting",
    "UserDevice",
];

/// `impl … Device for <型> {` の行なら型の名前を返す。コメントの行は数えない。
fn implemented(line: &str) -> Option<&str> {
    let line = line.trim_start();
    if !line.starts_with("impl") {
        return None;
    }
    let (head, rest) = line.split_once(" for ")?;
    if head.rsplit([' ', ':', '>']).next() != Some("Device") {
        return None;
    }
    rest.strip_suffix(" {")
}

/// コメントの行を除き、改行をまたいで数えた `Device for` の件数。[`implemented`] が読めない複数行の見出しを見つける。
fn headers(source: &str) -> usize {
    let code: Vec<&str> = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .flat_map(str::split_whitespace)
        .collect();
    code.windows(2)
        .filter(|pair| pair[1] == "for" && pair[0].rsplit([':', '>']).next() == Some("Device"))
        .count()
}

/// `source` の `name` の `impl` の、開きの行から同じ字下げの閉じ括弧まで。
fn block<'a>(source: &'a str, name: &str) -> &'a str {
    let mut heads = source
        .lines()
        .filter(|line| implemented(line) == Some(name));
    let head = heads.next().expect(name);
    assert!(heads.next().is_none(), "{name}");
    let start = source.find(head).expect("head");
    let indent = &head[..head.len() - head.trim_start().len()];
    let end = format!("\n{indent}}}\n");
    let rest = &source[start..];
    &rest[..rest.find(&end).expect("end of the block")]
}

/// `lost_generation` の本体。最初の `}` までを読むので、中に波括弧を持つ本体は [`PRODUCT`] の字句と一致せずに落ちる。
fn body(block: &str) -> Option<&str> {
    let rest = &block[block.find("fn lost_generation(&self) -> Option<u64> {")?..];
    Some(rest[rest.find('{')? + 1..rest.find('}')?].trim())
}

/// `lost_notify` の本体。上書きが無ければ `None`。読み方は [`body`] と同じ。
fn notify_body(block: &str) -> Option<&str> {
    let rest = &block[block.find("fn lost_notify(")?..];
    Some(rest[rest.find('{')? + 1..rest.find('}')?].trim())
}

fn crates() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
}

fn sources(dir: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("source directory") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn every_product_device_overrides_lost_generation() {
    for (file, name, expected) in PRODUCT {
        let source = std::fs::read_to_string(crates().join(file)).expect(file);
        assert_eq!(body(block(&source, name)), Some(expected), "{file} {name}");
    }
}

#[test]
fn wrapping_devices_forward_lost_notify_and_others_do_not_override_it() {
    let mut forwarding = 0;
    for (file, name, _) in PRODUCT {
        let source = std::fs::read_to_string(crates().join(file)).expect(file);
        let expected = NOTIFY_FORWARDING
            .contains(&name)
            .then_some("self.inner.lost_notify()");
        forwarding += usize::from(expected.is_some());
        assert_eq!(notify_body(block(&source, name)), expected, "{file} {name}");
    }
    assert_eq!(forwarding, NOTIFY_FORWARDING.len());
}

#[test]
fn no_device_implementation_is_left_unlisted() {
    let mut files = Vec::new();
    for member in std::fs::read_dir(crates()).expect("crates") {
        let src = member.expect("entry").path().join("src");
        if src.is_dir() {
            sources(&src, &mut files);
        }
    }
    let mut product = 0;
    for path in files {
        let file = path
            .strip_prefix(crates())
            .expect("under crates")
            .to_string_lossy()
            .replace('\\', "/");
        let source = std::fs::read_to_string(&path).expect("source");
        assert_eq!(
            headers(&source),
            source.lines().filter_map(implemented).count(),
            "{file}: a header that is not on one line"
        );
        for name in source.lines().filter_map(implemented) {
            if PRODUCT.iter().any(|(f, n, _)| *f == file && *n == name) {
                product += 1;
                continue;
            }
            let base = name.split('<').next().expect("name");
            assert!(TEST_ONLY.contains(&base), "{file}: {name}");
        }
    }
    assert_eq!(product, PRODUCT.len());
}

/// 行の読み方の確かめ。
#[test]
fn only_device_implementations_are_read() {
    assert_eq!(implemented("impl Device for A {"), Some("A"));
    assert_eq!(
        implemented("    impl<D: Device> Device for B<D> {"),
        Some("B<D>")
    );
    assert_eq!(implemented("impl a::device::Device for C {"), Some("C"));
    assert_eq!(implemented("/// impl Device for D {"), None);
    assert_eq!(implemented("impl NotADevice for E {"), None);
    for split in [
        "impl<D> Device for F<D>\nwhere\n    D: Copy,\n{",
        "impl<\n    D: Copy,\n> a::Device for F<D> {",
        "impl<D> Device\n    for F<D>\n{",
    ] {
        assert_eq!(split.lines().filter_map(implemented).count(), 0);
        assert_eq!(headers(split), 1, "{split}");
    }
    assert_eq!(
        headers("/// impl Device for D {\nimpl NotADevice for E {"),
        0
    );
    assert_eq!(
        body("fn lost_generation(&self) -> Option<u64> {\n None\n}"),
        Some("None")
    );
    assert_eq!(body("fn generation(&self) -> u64 { 0 }"), None);
}
