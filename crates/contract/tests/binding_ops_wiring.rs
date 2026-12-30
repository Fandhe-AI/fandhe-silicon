//! Metal・Vulkan・CUDA・GL の device が、束縛の組と配置を作る口を返すことを守る（TASK-152）。
//!
//! 対象はソースの文字列なので feature・target ではゲートしない。口の動きは `src/binding_ops.rs` と背後実装ごとの試験が照らす。

const METAL: &str = include_str!("../src/backend_metal.rs");
const VULKAN: &str = include_str!("../src/backend_vulkan.rs");
const CUDA: &str = include_str!("../src/backend_cuda.rs");
const GL: &str = include_str!("../src/backend_gl/device.rs");

const SIGNATURE: &str = "fnbindings(&self)->Option<&dynfandhe_silicon_core::binding::BindingOps>";

/// 空白を除いた列。コメントの行は落とす。
fn squeezed(source: &str) -> String {
    source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .flat_map(str::chars)
        .filter(|c| !c.is_whitespace())
        .collect()
}

#[track_caller]
fn assert_once(source: &str, body: &str) {
    let what = format!("{SIGNATURE}{body}");
    assert_eq!(squeezed(source).matches(&what).count(), 1, "{what}");
}

#[test]
fn each_backend_returns_its_device_as_the_port() {
    for source in [METAL, VULKAN, CUDA, GL] {
        assert_once(source, "{Some(self)}");
    }
}

#[test]
fn the_shared_metal_device_forwards_the_port() {
    assert_once(METAL, "{self.inner.bindings()}");
}
