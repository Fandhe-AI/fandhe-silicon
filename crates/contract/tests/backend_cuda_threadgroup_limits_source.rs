//! CUDA の dispatch の記録が、1 グループの大きさと共有メモリを上限に照らすことを、ソースの字句で照らす（TASK-2064 のポインタ）。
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
        assert!(
            body.contains("\n            threadgroup_memory,\n        )"),
            "{name} drops the threadgroup memory"
        );
    }
    assert_eq!(
        SOURCE.matches("self.record_dispatch(").count(),
        methods.len()
    );
}

/// 記録の時点の、共有メモリの合計とパイプラインの上限の照らし。
const MEMORY_CHECK: &str =
    "compute_extension::check_dynamic_memory(record.shared_mem_bytes, dynamic_memory_limit)?;";

/// 上限は、作成のときに `settle_group_memory` が決めてパイプラインの表に入れた値を読む。
#[test]
fn the_shared_memory_is_checked_once_with_the_limit_of_the_pipeline() {
    let body = between(SOURCE, "\n    fn record_dispatch(", "\n    }\n");
    let (before, _) = body.split_once(MEMORY_CHECK).expect("check");
    assert_eq!(body.matches("check_dynamic_memory(").count(), 1);
    assert_eq!(before.matches("entry.dynamic_memory_limit,").count(), 1);
    assert_eq!(
        SOURCE
            .matches("let dynamic_memory_limit = self.settle_group_memory(")
            .count(),
        1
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
        MEMORY_CHECK,
        "check_requirements(",
        "self.pipeline_extension_values(",
        "self.record_transfer(encoder,",
    ];
    let positions: Vec<usize> = steps
        .iter()
        .map(|step| body.find(step).unwrap_or_else(|| panic!("missing {step}")))
        .collect();
    assert!(positions.is_sorted(), "{positions:?}");
}
