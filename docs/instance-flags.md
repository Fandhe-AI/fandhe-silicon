# 背後実装の指定の対応の試験（TASK-1390）

TASK-1390 の作業を進めるにあたり、試験の所在と動きを置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1390。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 試験 | `crates/core/tests/backend_name_mapping.rs` |
| 宣言 | `crates/core/Cargo.toml` の `[[test]]`（`name = "backend_name_mapping"`・`required-features = ["test-support"]`） |
| 使う部品 | `BackendKind`・`BackendSet`（TASK-139）・`StubDevice`・`check_webgpu_ports`・`WEBGPU_PORT_UNSUPPORTED` |
| 旗の型の実装 | `crates/core/src/instance_flags.rs` |
| 旗の型の公開のパス | `fandhe_silicon_core::instance_flags::InstanceFlags`（feature の条件なし） |

## 背後実装の指定の対応の試験（1/6）

試験の中に 5 行の表を持つ。3 行は `BackendKind` の `Vulkan`・`Metal`・`Dx12Compute` に当たり、残り 2 行は要素を持たない。`BackendKind::Cuda` に当たる行は無い。
`BackendKind` は `#[non_exhaustive]` なので、外の crate からは `_` の腕なしで `match` できない。網羅は `BackendSet::all()` の要素数と `to_kind` で実行時に確かめる。

| 試験 | 確かめること |
| ---- | ------------ |
| `every_backend_kind_is_a_row_or_the_cuda_element` | `BackendSet::all()` の bit が `0b1111`、要素が 4 つ。各要素の `BackendKind` が表のちょうど 1 行に当たるか、`Cuda` である |
| `named_rows_map_to_single_set_constants` | 3 行で `BackendSet::from_kind` が単独の定数と等しく、`to_kind` で元の値に戻る |
| `rows_without_an_element_leave_the_set_at_four` | 要素を持たない行が 2 つ。3 行の `from_kind` の和の `complement()` が `BackendSet::CUDA`。要素数は 4 のまま |
| `cuda_has_no_named_row` | 表のどの行も `Cuda` を持たない |
| `browser_port_keys_are_unsupported_on_the_stub_device` | 4 つの背後実装と 3 つのプロファイルの `StubDevice` で、`WEBGPU_DEVICE_PORT`・`WEBGPU_HANDLE_PORT` の `query_ex` が `WEBGPU_PORT_UNSUPPORTED`、`query` が `Unsupported`。`check_webgpu_ports` が通る |

## instance の旗の型（2/6）

`InstanceFlags` は旗ごとに 1 bit を持つ集合の型で、bit は非公開の field に持つ。`Default` は空の集合。既知の外の bit は持てず、`from_bits` は `None` で拒み、`from_bits_truncate` は落とす。

| 定数 | bit |
| ---- | --- |
| `DEBUG` | 0 |
| `VALIDATION` | 1 |
| `DISCARD_HAL_LABELS` | 2 |
| `ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER` | 3 |
| `GPU_BASED_VALIDATION` | 4 |
| `VALIDATION_INDIRECT_CALL` | 5 |
| `AUTOMATIC_TIMESTAMP_NORMALIZATION` | 6 |
| `STRICT_WEBGPU_COMPLIANCE` | 7 |

口はすべて `const fn` で、`empty`・`all`・`bits`・`from_bits`・`from_bits_truncate`・`contains`・`intersects`・`is_empty`・`union`・`intersection`・`difference`・`insert`・`remove` がある。
組の値は `debugging()`（`DEBUG`・`VALIDATION`・`VALIDATION_INDIRECT_CALL`）と `advanced_debugging()`（`debugging()` に `GPU_BASED_VALIDATION` を足したもの）。
`effective` は `GPU_BASED_VALIDATION` を含む値に `VALIDATION` を足して返し、含まない値はそのまま返す。元の値は書き換えない。

| 試験 | 確かめること |
| ---- | ------------ |
| doctest（型と公開の関数ごとに 1 本、計 17 本） | 型の `Default` が空であること、各口の返し |
| `bit_positions_are_fixed` | 8 定数の bit が `1 << 0` から `1 << 7` |
| `all_has_eight_flags` | `all()` が `0xFF` で 8 つの旗 |
| `default_is_empty` | `Default` が `empty()` と等しい |
| `from_bits_rejects_unknown_and_truncate_drops` | 既知の外の bit を `from_bits` が拒み、`from_bits_truncate` が落とす |
| `debugging_contents` | 3 つの旗で `GPU_BASED_VALIDATION` を含まない |
| `advanced_debugging_contents` | `debugging()` に `GPU_BASED_VALIDATION` を足した値と等しい |
| `effective_adds_validation_only_with_gpu_based` | `GPU_BASED_VALIDATION` を含むときだけ `VALIDATION` が足され、元の値は変わらない |
| `insert_remove_match_union_difference` | `insert`・`remove` が `union`・`difference` と同じ結果 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support --test backend_name_mapping
cargo test -p fandhe-silicon-core --lib instance_flags
cargo test -p fandhe-silicon-core --doc instance_flags
```

## 段の表

| 段 | Issue | 題 |
| -- | ----- | -- |
| 1/6 | #15455 | 背後実装の指定の対応の総当たりの試験 |
| 2/6 | #15456 | instance の旗の型 |
