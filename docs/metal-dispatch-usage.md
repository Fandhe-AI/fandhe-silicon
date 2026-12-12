# Metal の dispatch の束縛の用途の検査（TASK-1806）の所在と本リポの現状

TASK-1806 の作業のうち、Metal の背後実装の `CommandQueue::dispatch_ex`（`dispatch` と `dispatch_checked` から届く経路を含む）が、束縛のバッファの用途を記録の時点に照らす形と、device に触らない試験の所在を置く。
private spec 側の記録に従う（ポインタのみ）。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1806。ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 口 | `crates/contract/src/backend_metal.rs` の `impl CommandQueue for MetalDevice` の `dispatch_ex`。`dispatch` と `dispatch_checked` も最後は `dispatch_ex` を呼ぶ | `git grep -n -F "fn dispatch_ex(" -- crates/contract/src/backend_metal.rs` |
| 用途の照らし | 同じファイルの非公開の純粋関数 `check_binding_usage`。device に触らない | `git grep -n -F "fn check_binding_usage(" -- crates/contract/src/backend_metal.rs` |
| 用途の判定 | 共通の crate の `validate_usage_for_role` に `UsageRole::StorageBinding` を渡す | `git grep -n -F "UsageRole::StorageBinding" -- crates/contract/src/backend_metal.rs` |

## 束縛の用途の照らし（1/3）

契約の `Binding` は束縛の種類を持たない。束縛はすべて storage の束縛として扱い、確保のときに device の表へ記録した用途に `STORAGE` が無いバッファの束縛は、記録の時点で `InvalidArgument` で拒む。判定は表の記録の値で行い、呼び手の `BufferHandle::usage()` は使わない。文言は操作の名前 `dispatch_ex` と足りない用途の名前 `STORAGE` を含む。

`dispatch_ex` の照らす順は次のとおり。拒んだときは `Err` を返すだけで、記録先・表・device の状態を変えない。

| 段 | 照らす内容 | 返す値 |
| -- | ---------- | ------ |
| 1 | device がロストしていない | ロストの失敗 |
| 2 | 記録先がこの device の開いている表にある | `InvalidArgument` |
| 3 | パイプラインがこの device のもので、表にある | `DeviceMismatch`・`InvalidArgument` |
| 4 | 全部の束縛のバッファの表での照らし（別の device・表に無い・世代違い） | `DeviceMismatch`・`InvalidArgument` |
| 5 | 束縛の用途（並びの順。`STORAGE` が無ければ拒む） | `InvalidArgument` |
| 6 | 引数の値（`check_dispatch_args`） | `InvalidArgument` |
| 7 | パイプラインが持つ能力の要求 | `CapabilityInsufficient` |

## device に触らない試験

どれも `crates/contract/src/backend_metal.rs` の `precheck_tests` module にあり、どの OS でも流れる。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `binding_usage_without_storage_is_rejected_with_the_operation_and_usage_names` | 空の用途・`STORAGE` を除く 12 値の各 1 値・`UPLOAD \| DOWNLOAD \| UNIFORM` | `InvalidArgument` で、文言に `dispatch_ex` と `STORAGE` を含む |
| `binding_usage_with_storage_passes` | `STORAGE` だけ・`STORAGE \| UPLOAD \| DOWNLOAD`・13 値すべての和 | `Ok` |
| `binding_usage_passes_exactly_for_subsets_containing_storage` | 13 値の全部分集合（8192 通り） | 通るのは `STORAGE` を含むときだけ。期待は実装の関数と別に、ビットの有無で書く |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::precheck_tests::binding_usage_
```

3 件が通る。

## 用途の申告と申告のない操作の拒否の device の要る試験（2/3）

`crates/contract/tests/backend_metal_usage_binding.rs` にある。公開の口 `MetalDeviceProvider::request`・`Device::memory()`・`queue()`・`compute()` だけを呼び、どれも `#[ignore]` 付き。

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `a_dispatch_binding_without_storage_is_rejected_and_records_nothing` | `UPLOAD \| DOWNLOAD` のバッファを束縛した `dispatch`。続けて `STORAGE` を持つバッファの `dispatch` | 前者は `InvalidArgument`（文言に `dispatch_ex` と `STORAGE`）で、記録 0 件の `submit` は `Ok`・内容は変わらない。後者は `Ok` で、記録のある `submit` は `Unsupported` |
| `a_storage_binding_is_accepted_with_any_other_usages_declared` | `STORAGE`・`STORAGE \| UNIFORM`・`STORAGE \| UPLOAD \| DOWNLOAD \| UNIFORM` | どれも `dispatch` が `Ok` |
| `binding_handle_checks_come_before_the_usage_check` | 1 つめは用途の足りないバッファ、2 つめは別の device のバッファ | `DeviceMismatch` |
| `copy_and_clear_without_the_needed_usage_are_rejected_and_keep_the_contents` | 元が `DOWNLOAD` を欠く・先が `UPLOAD` を欠く・クリアの対象が `UPLOAD` を欠く組と、必要な用途を持つ組 | 欠く組は `InvalidArgument`（文言に操作の名前と欠く用途の名前）で内容は変わらない。持つ組は `Ok` |
| `a_copy_length_that_is_not_a_multiple_of_four_is_rejected` | 長さ 6・元の位置 2 のコピーと、位置 4・長さ 8 のコピー | 前 2 つは `InvalidArgument`、最後は `Ok` |
| `declared_uniform_and_storage_usages_are_accepted_and_the_query_returns_them` | `UNIFORM`・`STORAGE`・`UNIFORM \| STORAGE` の確保 | `Ok` で、`usage()` は渡した値 |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait --test backend_metal_usage_binding
```

macOS 以外では 0 件になる。device の無い macOS では `#[ignore]` の 6 件が `ignored` と数えられる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | `dispatch_ex` の束縛に用途の照らしを呼ぶ・device に触らない試験・本頁 | #16746 |
| 2/3 | 用途の申告と申告のない操作の拒否の device の要る試験 | #16747 |
