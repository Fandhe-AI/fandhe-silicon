# パイプラインのコンパイル結果の情報の型と取得の口（TASK-1688）の所在と本リポの現状

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1688。ポインタのみ）。

## 所在

feature の条件なしで公開する。外部依存は無い。

| 名前 | 種類 | 場所 |
| ---- | ---- | ---- |
| `PipelineCompileInfo`・`PipelineExecutableInfo`・`CompileStatistic`・`CompileStatisticValue`・`InternalRepresentation` | 値の型 | `crates/core/src/pipeline_compile_info.rs`（`fandhe_silicon_core::pipeline_compile_info`） |
| 5 つの鍵と `PIPELINE_COMPILE_INFO_KEYS` | 定数 | 同上 |
| `ComputeOps::pipeline_compile_info`・`ComputeOps::pipeline_occupancy` | 既定の本体を持つメソッド | `crates/core/src/execution/compute.rs`（`fandhe_silicon_core::execution::ComputeOps`） |

`ScopedDevice` は 2 つの操作を中の device へそのまま渡す。

## 型と欄

- 5 つの型はどれも `#[non_exhaustive]` で、欄は `pub`。外の crate から構造体式では作れず、`new` と `with_…` で作る（`PipelineExecutableInfo` に `compile_fail,E0639` の doctest）
- `PipelineCompileInfo` は `executables: Vec<PipelineExecutableInfo>`
- `PipelineExecutableInfo` は `name`・`description`・`registers_per_thread: Option<u32>`・`statistics: Option<Vec<CompileStatistic>>`・`representations: Option<Vec<InternalRepresentation>>`。`new(name, description)` は 3 つの `Option` を `None` で作り、`with_registers_per_thread`・`with_statistics`・`with_representations` で値を持たせる
- `CompileStatistic` は `name`・`description`・`value`。`CompileStatisticValue` は `Bool`・`I64`・`U64`・`F64`
- `InternalRepresentation` は `name`・`description`・`is_text: bool`・`data: Vec<u8>`

## `None` と `Some(空)` の違い

取れない項目は `None`、取れたが 0 件の項目は `Some` の空の一覧で表す。`with_statistics(Vec::new())` と `with_representations(Vec::new())` は `Some(空)` を作り、`new` の `None` と等しくない。

## 鍵と一覧

鍵は `FeatureId` の定数で、文字列は `cap:` の後に定数の名前が続く。`PIPELINE_COMPILE_INFO_KEYS` はこの順に 5 つを持ち、ほかの鍵の一覧には入らない。鍵があることは、その項目を返せることを意味しない。

| 定数 | 問う項目 |
| ---- | -------- |
| `PIPELINE_COMPILE_INFO` | コンパイル結果の情報を返す操作 |
| `PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD` | スレッドあたりのレジスタ数 |
| `PIPELINE_COMPILE_INFO_STATISTICS` | 名前つきの統計 |
| `PIPELINE_COMPILE_INFO_REPRESENTATIONS` | 内部表現 |
| `PIPELINE_OCCUPANCY` | occupancy を返す操作 |

## 操作の口と既定の本体

- `pipeline_compile_info(&self, &PipelineHandle) -> Result<PipelineCompileInfo, ContractError>`
- `pipeline_occupancy(&self, &PipelineHandle, threads_per_group: u32, dynamic_group_memory_bytes: u64) -> Result<u32, ContractError>`

どちらの既定の本体も、引数を読まずに `UnsupportedExtensionDefault { op: "pipeline_compile_info" }`・`{ op: "pipeline_occupancy" }` を返す。上書きしない実装は必須の 3 つのメソッドだけで trait を満たす。

## 対応するテストと確かめ方

| 確かめる動き | テスト |
| ------------ | ------ |
| 鍵の順・重ならないこと・値の型・既定の本体 | `crates/core/tests/pipeline_compile_info.rs` |
| 包みの転送（2 つの操作が中へ届き、値が変わらない） | `crates/core/tests/scoped_device_forward.rs`・`scoped_device_scopes.rs` |
| 必須のメソッドの集合 | `crates/core/tests/compute_extension_ops_shape.rs` |

```bash
cargo test -p fandhe-silicon-core --test pipeline_compile_info --test scoped_device_forward --test compute_extension_ops_shape
cargo test -p fandhe-silicon-core --all-features --test scoped_device_forward
```
