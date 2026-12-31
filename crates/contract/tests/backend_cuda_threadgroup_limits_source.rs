//! CUDA の dispatch の記録が、1 グループの大きさを device の上限に照らすことを、ソースの字句で照らす（TASK-2064 のポインタ）。
//! device は開かないので、どの OS でも流れる。

const SOURCE: &str = include_str!("../src/backend_cuda.rs");

fn between<'a>(source: &'a str, from: &str, to: &str) -> &'a str {
    source
        .split_once(from)
        .and_then(|(_, rest)| rest.split_once(to))
        .map(|(body, _)| body)
        .unwrap_or_else(|| panic!("missing {from}"))
}

/// `CommandQueue` の実装の中の、名前が `name` の関数の本体。
fn queue_method(name: &str) -> &'static str {
    let (_, queue) = SOURCE
        .split_once("impl CommandQueue for CudaDevice {")
        .expect("queue");
    between(queue, &format!("\n    fn {name}("), "\n    }\n")
}

#[test]
fn every_dispatch_goes_through_the_one_record_function() {
    let methods = [
        "dispatch_ex",
        "dispatch_threads_ex",
        "dispatch_indirect_ex",
        "dispatch_with_attributes",
    ];
    for name in methods {
        let body = queue_method(name);
        assert_eq!(body.matches("self.record_dispatch(").count(), 1, "{name}");
        assert!(!body.contains("self.record_transfer("), "{name}");
    }
    assert_eq!(
        SOURCE.matches("self.record_dispatch(").count(),
        methods.len()
    );
}

#[test]
fn the_threadgroup_size_is_checked_once_with_the_device_limits() {
    let body = between(SOURCE, "\n    fn record_dispatch(", "\n    }\n");
    let call = "check_threadgroup_size(threads_per_threadgroup, &self.workgroup_limits)?;";
    assert_eq!(body.matches("check_threadgroup_size(").count(), 1);
    // `check_dispatch_record` の中で、WGSL から作ったカーネルの宣言した大きさとの一致を先に照らす。
    let steps = [
        "= check_dispatch_record(",
        "compute_extension::check_threads_per_group(threads_per_threadgroup, max_threads)?;",
        call,
        "compute_extension::check_dynamic_memory(",
        "check_requirements(",
        "self.record_transfer(encoder,",
    ];
    let positions: Vec<usize> = steps
        .iter()
        .map(|step| body.find(step).unwrap_or_else(|| panic!("missing {step}")))
        .collect();
    assert!(positions.is_sorted(), "{positions:?}");
}
