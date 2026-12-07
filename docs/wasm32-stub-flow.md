# stub device の代表フローの確かめの所在と本リポの現状（TASK-642）

試験用の device で、upload から読み戻しまでの代表フローを流す試験の所在と、本リポの現状の事実をまとめる。

## 記録の所在

記録の正は private spec 側（`docs/spec/05-tasks.md` の TASK-642。ポインタのみ）。本文は転記しない
（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## native の単体試験（1/3）

### 所在

`crates/contract/src/stub_flow_tests.rs`。契約の crate の lib の単体試験で、
`#[cfg(all(test, feature = "test-support"))]` の裏にある。device に触らず、`#[ignore]` は付けない。
試験用の device は [stub-device.md](./stub-device.md) を参照。

### 試験

| 試験 | 呼ぶ口 | 入力 | 照らす値 |
| ---- | ------ | ---- | -------- |
| `stub_flow_u32_boundary_bits_match_cpu_reference` | `allocate`・`upload`・`create_encoder`・`submit`・`poll`・`download_async`・`free` | 16 要素の u32（`0`・`1`・`u32::MAX`・`0x8000_0000`・`0x7FFF_FFFF` と決まった値。64 バイト） | 戻りが CPU の参照とバイト一致 |
| `stub_flow_f32_special_bits_match_cpu_reference` | 同上 | 16 要素の f32 のビット列（`-0.0`・NaN の別のビット・±無限大・非正規化数・最大値・最小の正規化数・通常の値） | 同上 |
| `stub_flow_empty_input_matches_cpu_reference` | 同上 | 0 バイト | 戻りが空で、CPU の参照と一致 |

### 照らす値

- CPU の参照は入力の写し（compute は走らない）。比べ方はバイト列の一致で、f32 は値でなくビット列で比べる。
- `poll` は `CompletionState::Complete` を返す。
- `download_async` の callback は、呼び出しの中で 1 回だけ呼ばれる。

### 確かめ方

土台のコミットは `e27197c3`。

```console
$ cargo test -p fandhe-silicon-contract --features test-support --lib stub_flow_tests
running 3 tests
test stub_flow_tests::stub_flow_empty_input_matches_cpu_reference ... ok
test stub_flow_tests::stub_flow_u32_boundary_bits_match_cpu_reference ... ok
test stub_flow_tests::stub_flow_f32_special_bits_match_cpu_reference ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 13 filtered out; finished in 0.00s
```

## wasm32 の Node での照合（2/3）

### 所在

- feature `stub-flow`（`wasm/crates/glue`。既定で無効）。有効にすると `fandhe-silicon-core` の `test-support` が有効になる
- export `stub_flow_f32`（`wasm/crates/glue/src/stub_flow.rs`）。feature の下だけにある

### 振る舞い

- 入力と出力の長さが違えば、何もせず 1 を返す
- 試験用の device に upload → 空の記録先の submit → poll → `download_async` を通し、戻りを `out` へ書いて 0 を返す
- どの段が失敗しても `out` は変えず 1 を返す。確保した buffer は成否に関わらず解放する
- 値は変換せずバイト列のまま通すので、`-0.0`・NaN のペイロード・非正規化数が保たれる

### 照合の行

固定の行として `wasm/node/cases.json` に 4 行ある。参照は入力と同じ列で、8 桁の 16 進で比べる。

| 行の id | build | 入力 |
| ------- | ----- | ---- |
| `stub-flow-empty` | scalar | 空 |
| `stub-flow-bits` | scalar | 16 語（±0・NaN 2 種・±Inf・非正規化数・最大有限値・最小正規数・通常の値） |
| `stub-flow-empty-simd128` | simd128 | 空 |
| `stub-flow-bits-simd128` | simd128 | `stub-flow-bits` と同じ |

- `scripts/wasm-node-check.sh` の cargo でビルドする経路は、scalar・simd128 とも `--features stub-flow` を付ける。`make wasm-size` と `make wasm-web-load-check` は feature なしでビルドする
- `--wasm`・`--wasm-simd128` で feature なしの `.wasm` を渡すと、この行は呼び出しの失敗として mismatch になる
- `reference` が `input` と違う `stub_flow_f32` の行は、終了コード 2 で止まる

### 確かめ方

- `make test-wasm-node-check`: 項目 140 が、参照の照らし・cargo の feature・本物の node での `run-glue.cjs`・実物の `cases.json` の 4 行を確かめる
- `make wasm-node-check` は Node と wasm-bindgen の CLI が要り、CI の `wasm-arm64` ジョブで流れる
