# バッファの確保の数え上げと割り当ての報告（TASK-204）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-204。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| 数え上げと台帳 | `crates/contract/src/resource_ledger.rs` の `ResourceCounts`・`BlockLedger`（crate の中だけ。`unsafe` なし） |
| 読み出し | `crates/core/src/device.rs` の `Device::internal_counters`・`Device::allocator_report`（既定の本体なし。feature の条件なし） |
| 数える背後実装 | `crates/contract/src/backend_vulkan.rs`・`backend_cuda.rs`・`backend_metal.rs` の `impl Device for` の 2 つの method |
| GL | `crates/contract/src/backend_gl/device.rs` の `GlDevice` の 2 つの method。再利用の一覧は無い（[gl-buffer-create](gl-buffer-create.md)） |
| 包む型 | `ScopedDevice`・`ValidationLayer`・CUDA・Vulkan の `Shared` の `SharedDevice`（`crates/contract/src/shared_device.rs`）・Metal の `Shared` の `SharedMetalDevice`（`crates/contract/src/backend_metal.rs`）は中の device の値をそのまま返す |
| 試験用の device | `StubDevice` は 1 つのバッファを 1 つのブロックとして数える。遅延解放の件数は `None` |
| 報告の型 | [allocator-report-types](allocator-report-types.md) |

## 数え方

数えるのはバッファだけで、テクスチャ・描画先・問合せの組は数えない。

| 出来事 | 変わる値 |
| ------ | -------- |
| `allocate` が `Ok`（再利用の一覧から取り出したとき） | 作成 +1 |
| `allocate` が `Ok`（新しく確保したとき） | 作成 +1・下位の確保 +1・保持中の大きさがブロックの大きさだけ増える |
| 発行済みのハンドルの `free`・`destroy` | 解放 +1。手放しを遅らせるときも、受け付けた時点で数える |
| ブロックを下位へ返した | 下位の解放 +1・保持中の大きさがブロックの大きさだけ減る |
| `allocate` の失敗 | 作成と下位の確保は数えない。確保の中で先に行う回収や再利用の一覧の空け直しで下位へ返した分は、下位の解放として数える |
| 別の device のハンドルや表に無いハンドルの解放 | 変わらない |

割り当ての報告は、発行済みのバッファを割り当てに、まだ返していない下位の確保をブロックに載せる。1 つのブロックに入る割り当ては 1 つまで（Metal と CUDA の一時資源の領域だけは、1 つのブロックに複数が入る。[transient-buffer](transient-buffer.md)）。
再利用の一覧にあるバッファと、手放しを待つバッファは、割り当てが無く使用中 0 のブロックとして載る。名前と利用者データは `None`。
読み出しは失敗せず、回収も投入の駆動もしない。遅延解放の件数はバッファの分で、`pending_release_count` と同じ値。
ただし Vulkan では `pending_release_count` だけが解放を遅らせた描画先も足すので、そのような描画先がある間は値が異なる。

| 背後実装 | ブロックの大きさ | 割り当ての大きさ |
| -------- | ---------------- | ---------------- |
| Vulkan | `vkAllocateMemory` に渡した大きさ | 確保の長さ |
| CUDA | 確保の長さ（一時資源の領域は 16 MiB） | 確保の長さ |
| Metal | 確保の長さ（一時資源の領域は 16 MiB） | 確保の長さ |
| GL | 確保の長さ | 確保の長さ |

CUDA で、手放してよいことを確かめられずに GPU へ返さなかったバッファは、使用中 0 のブロックとして載り続け、下位の解放に数えない。

GL で、context の順番が来ないか、投入が使い終えたことを確かめていないために消していないバッファは、使用中 0 のブロックとして載り、遅延解放の件数に入る。消したときに下位の解放に数える。

Metal で、呼び出し元から取り込んだバッファは、確保も解放も数えず、報告にも載せない。

## `Device` を実装する側

2 つの method は必須で、数えた値だけを返す。ほかの device を包む型は、中の device の値を返す。

## 試験

device に触らない試験は、`resource_ledger` の 7 本と `crates/core/tests/device_resource_report.rs` の 3 本（同じ 2 つのファイルにあるメモリの報告の試験は [memory-usage-report](memory-usage-report.md)）。後者は `StubDevice` と、それを包む 2 つの型の値を照らす。GL の値は、模擬の GL を使う `backend_gl::device` の `a_buffer_is_allocated_zeroed_counted_and_deleted_once` などが照らす。device の要る試験は、共通の本体 `crates/contract/src/resource_report_cases.rs` を背後実装ごとのファイルから呼ぶ。同じファイルにはメモリの報告の試験もあり、下の本数に数えない。

| 背後実装 | ファイル | 本数 |
| -------- | -------- | ---- |
| Vulkan | `crates/contract/src/backend_vulkan/resource_report_device_tests.rs` | 7 |
| CUDA | `crates/contract/src/backend_cuda/resource_report_device_tests.rs` | 6 |
| Metal | `crates/contract/src/backend_metal/imp/resource_report_device_tests.rs` | 4 |

`SharedDevice` の転送は `crates/contract/tests/shared_device_forward.rs` の `every_declared_method_reaches_the_shared_device` が、ソースの字句で照らす。

取り込んだバッファの試験は `crates/contract/src/backend_metal.rs` の `freeing_an_imported_buffer_keeps_its_contents_and_the_pool`（feature `native-handles`）。

```text
cargo test -p fandhe-silicon-core --features api-validation,test-support --test device_resource_report
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib resource_ledger
cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device
cargo test -p fandhe-silicon-contract --features backend-vulkan,fault-injection,native-blocking-wait --lib -- --ignored resource_report_device_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,fault-injection,native-blocking-wait --lib -- --ignored resource_report_device_tests
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --lib -- --ignored resource_report_device_tests
```

## 完了の条件の確かめ（5/5）

件数の基準は main のコミット `9f1f99c5`（4/5 の squash）。device の要る試験は、この確かめでは流していない。

### squash

| 段 | PR | 短い SHA |
| -- | -- | -------- |
| 1/5 | #23126 | `e5e7b4fd` |
| 2/5 | #23133 | `77820058` |
| 3/5 | #23142 | `f1f10611` |
| 4/5 | #23162 | `9f1f99c5` |

### 名前の件数

- 行: `git grep -n -w <名前> 9f1f99c5 -- crates | wc -l`
- ファイル: `git grep -l -w <名前> 9f1f99c5 -- crates | wc -l`

| 名前 | 行 | ファイル |
| ---- | -- | -------- |
| `internal_counters` | 100 | 48 |
| `allocator_report` | 178 | 54 |
| `ResourceCounts` | 19 | 4 |
| `BlockLedger` | 14 | 4 |

`allocator_report` の行には、module の名前として現れる行も入る。

### 試験の件数

device の要らない試験は、main のコミット `d44b15de` で流した。どれも失敗は 0。

| コマンド | 結果 |
| -------- | ---- |
| `cargo test -p fandhe-silicon-core --features api-validation,test-support --test device_resource_report` | 3 passed |
| `cargo test -p fandhe-silicon-contract --features backend-vulkan --lib resource_ledger` | 5 passed |
| `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl --lib backend_gl::device` | 10 passed |
| `cargo test -p fandhe-silicon-contract --no-default-features --features backend-gl,graphics --lib backend_gl::device` | 11 passed |

device の要る試験の数は、`#[ignore]` の属性の行数で示す（`git show 9f1f99c5:<ファイル> | grep -cE '^\s*#\[ignore'`）。

- `crates/contract/src/backend_vulkan/resource_report_device_tests.rs`: 7
- `crates/contract/src/backend_cuda/resource_report_device_tests.rs`: 6
- `crates/contract/src/backend_metal/imp/resource_report_device_tests.rs`: 4

### unsafe の差と依存の差

| squash | unsafe の差（行） | 依存の指定のファイルの差 |
| ------ | ----------------- | ------------------------ |
| `e5e7b4fd` | 0 | なし |
| `77820058` | 0 | なし |
| `f1f10611` | 0 | なし |
| `9f1f99c5` | 0 | `crates/core/Cargo.toml` の 4 行 |

- unsafe（コメントの行を除く）: `git diff -U0 <c>^ <c> -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -v '^[-+][[:space:]]*//' | grep -c -w unsafe`
- 依存: `git diff --stat <c>^ <c> -- Cargo.toml Cargo.lock 'crates/*/Cargo.toml' deps-approved.toml deny.toml`
- `9f1f99c5` の 4 行は、試験 `device_resource_report` の `[[test]]` の登録で、依存と feature の増減は無い。

### CI の run

- `9f1f99c5` の push の run `51898748579` は `cancelled`。
- `9f1f99c5` を含む main のコミット `cc61f72b` の push の run `51901270967` は `success`。
    - headSha: `cc61f72baebe81511f684215ba0c6782ebaf408d`
    - 含むことの確かめ: `git merge-base --is-ancestor 9f1f99c5 cc61f72b` の終了コードが 0
    - 確かめ: `gh run view 51901270967 -R Fandhe-AI/fandhe-silicon --json conclusion,event,headBranch,headSha,jobs`
    - `ci-complete`・`make check`・`make verify`・`make deny`・wasm32 の job・hook script tests（ubuntu・macOS）・`make verify + build-profiles (macos-latest)` はどれも `success`。PR の題の job は `skipped`
