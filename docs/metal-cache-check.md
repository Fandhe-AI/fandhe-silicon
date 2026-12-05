# Metal の成果物キャッシュの照らしの試験（TASK-503）の所在と、本リポの現状の事実

Metal の binary archive と metallib を core の成果物キャッシュ（`CacheStore`・`Ledger`）に通す試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

private spec 側の記録に従う（ポインタのみ。TASK-503）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 |
| ---- | ---- |
| キャッシュの入れ物・エントリ・台帳 | `crates/core/src/artifact_cache.rs`。[artifact-cache-check](artifact-cache-check.md) |
| Metal のキーの組み立て | `crates/contract/src/backend_metal.rs` の `metal_cache_key`。[pipeline-cache-key](pipeline-cache-key.md) |
| 入力のケース | `fandhe_silicon_core::parity::case_inputs` の `CaseId::E2`（Relu） |
| 試験 | `crates/contract/src/metal_cache_check_device_tests.rs`（契約の crate の単体試験のビルドの中の module） |

## 試験の枠と device に触らない部品（1/8）

module は `crates/contract/src/lib.rs` で、単体試験のビルドの `backend-metal`・`artifact-inspection`・`native-blocking-wait`・`test-support` の feature の組で有効になる。

部品:

| 部品 | 動き |
| ---- | ---- |
| `relu_input`・`input_bytes`・`expected_bytes` | `CaseId::E2` の入力と、`reference()` の出力をネイティブのバイト列にしたもの。形が違えば固定の英語の `PartError` |
| `break_bytes` | 長さを保ち、元と違う列を返す。ASCII に限らない。空は `None` |
| `rewritten` | `compiler_version`・`target`・`driver_version` の 1 欄だけを書き換えたキー |
| `hex` | 2 桁の小文字の 16 進 |
| `cache_line`・`output_line`・`driver_line` | 標準出力の行の組み立て。パス・PID・環境変数の中身は含めない |

試験（`pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `breaking_keeps_the_length_and_changes_the_bytes` | 長さ 1〜16 と大きめの長さで、長さが同じで元と違う。全 0 の入力で ASCII の外のバイトが出る。空は `None` |
| `rewriting_one_field_changes_only_that_field_of_the_key` | 3 欄それぞれで書き換えたキーは元と違い、その欄だけを戻すと元と等しい。`compiler_version` は `u64::MAX` で 0 に回る。`target` は `metal-msl`・`metal-metallib` と違う。`driver_version` は `None` でも `Some` になる |
| `the_expected_bytes_are_the_reference_of_the_relu_case` | 期待のバイト列が `CaseId::E2.reference()` の f32 の列のネイティブのバイト列と同じで、入力と要素数が等しい |
| `the_output_lines_have_fixed_wording` | 経路・段・`load` の結果の全組で行の字句が固定。`hex` と `driver_version` の行の値 |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,artifact-inspection,native-blocking-wait,test-support --lib metal_cache_check_device_tests
```

4 件が通る（`ignored` は 0）。
