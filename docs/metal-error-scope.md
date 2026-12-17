# Metal の device でのエラーの範囲の試験（TASK-1451）の所在と、本リポの現状の事実

Metal の device でエラーの範囲（`Validation`・`OutOfMemory`・`Internal`）が捕捉する値を照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1451。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

範囲の部品は [error-scope-capture.md](error-scope-capture.md)・[error-scope-device.md](error-scope-device.md) を参照する。

| 項目 | 名前 | ファイル |
| ---- | ---- | -------- |
| 試験 | `backend_metal_error_scope` | `crates/contract/tests/backend_metal_error_scope.rs` |
| 確保だけを失敗にする device | `FailingAllocation` | 同上 |
| 3 つの範囲で囲む関数 | `caught` | 同上 |

確かめ方は `git grep -n "<名前>" -- crates/contract/tests/backend_metal_error_scope.rs`。

## 試験（2/4）

操作と、返る値と、捕捉する範囲。

| 操作 | 返る値 | 捕捉する範囲 |
| ---- | ------ | ------------ |
| `memory().allocate(0, ..)` | `InvalidArgument` | `Validation` |
| 終端を越える `memory().upload` | `InvalidArgument` | `Validation` |
| 別の device が確保したバッファへの `memory().upload` | `DeviceMismatch` | `Validation` |
| 壊れた MSL の `compute().create_pipeline` | `ArtifactRejected`（`kind` は `msl`） | `Validation` |
| 確保だけを失敗にする device の `memory().allocate` | `AllocationFailed`（差し込みの値） | `OutOfMemory` |
| 差し込みで失敗にした投入の `wait_blocking` | `BackendFailure`（差し込みの値） | `Internal` |

どの試験も、3 種類の範囲を全部開き、範囲の値を戻り値の複製と比べる。

| 試験 | 照らす値 |
| ---- | -------- |
| `only_the_allocation_scope_captures_a_failed_allocation` | device に触らない。確保の戻り値は `AllocationFailed { requested_bytes: 64 }`。`OutOfMemory` の範囲だけが同じ値を持つ |
| `rejected_calls_are_captured_by_the_validation_scope` | 上の `Validation` の 4 行を 1 行ずつ。`Validation` の範囲だけが戻り値と同じ値を持つ。続けて 2 件起こすと、値は最初の 1 件で `suppressed_count` は 1 |
| `a_failed_allocation_is_captured_by_the_out_of_memory_scope` | Metal の device を包んだ形で、上の確保の行と同じ値。包みを通した `upload` と `download_blocking` は失敗せず値を保つ |
| `a_failed_submission_is_captured_by_the_internal_scope` | `wait_blocking` が `BackendFailure { op: "wait_blocking", backend: Metal, detail: "injected" }` を返し、`Internal` の範囲だけが同じ値を持つ。世代は変わらず、次の空の投入の `wait_blocking` は `Ok(())` |
| `errors_outside_a_scope_are_only_returned` | 範囲を開く前と閉じた後のエラーは戻り値だけで返る。間に開いた範囲の `pop` は `None`。`take_uncaptured_errors()` は `(vec![], 0)` で、登録した通知の関数は呼ばれない |

- ファイル: `crates/contract/tests/backend_metal_error_scope.rs`
- `required-features`: `backend-metal`・`fault-injection`・`native-blocking-wait`・`test-support`
- cfg: device に触らない 1 本は全 OS。device に触る 4 本は `target_os = "macos"`
- ignore の属性の理由（device に触る 4 本）: `touches the Metal device; run only in a dedicated device session`
- 本体の上限（device に触る 4 本）: 30 秒

## 確かめ方

```text
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait,test-support --test backend_metal_error_scope
```

Linux では 1 件が通り、`ignored` は 0 件。macOS では 1 件が通り、4 件が `ignored` と数えられる。
