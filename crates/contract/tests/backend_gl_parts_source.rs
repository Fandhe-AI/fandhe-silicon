//! 公開の口が、部品の表（`instance.rs` の `PARTS`）を渡すことをソースの字句で固定する（TASK-2600 のポインタ）。
//!
//! 空の表を渡しても、GL を開かない試験は落ちない。本物の EGL を開く試験は既定で流れないので、字句で照らす。

/// 空白を除いたソース。整形の違いに依らずに照らす。
fn instance_source() -> String {
    include_str!("../src/instance.rs")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

#[test]
fn new_passes_the_product_parts() {
    let body = "pubfnnew(descriptor:&InstanceDescriptor)->Result<Self,ContractError>{\
                Self::from_parts(descriptor,enabled_backends(),PARTS)}";
    assert_eq!(instance_source().matches(body).count(), 1);
}

#[test]
fn request_with_passes_the_product_parts() {
    let body = "pubfnrequest_with(descriptor:&InstanceDescriptor,req:DeviceRequest,)\
                ->Result<Box<dynDevice>,ContractError>{\
                request_from_parts(descriptor,enabled_backends(),PARTS,SHADER_LOG_BACKENDS,req,)}";
    assert_eq!(instance_source().matches(body).count(), 1);
}
