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

## 完了の条件の確かめ（3/3）

stub device の代表フローの試験と Node の照合について、本リポで観測できる事実を、コマンドと出力だけで記録する（TASK-642）。

時点のコミット: `1f5d4a3e`（この変更の土台）。CI の run は `47721152677`（`ci.yml`・`push`・同コミット）。

| # | 確かめ | コマンド | 結果 |
| - | ------ | -------- | ---- |
| (1) | contract の試験の宣言 | `grep -nE '#\[test\]\|#\[ignore\|fn stub_flow' crates/contract/src/stub_flow_tests.rs` と `grep -n -B1 'mod stub_flow_tests' crates/contract/src/lib.rs` | `#[test]` が 3 つで `#[ignore` は 0 件。mod は `cfg(all(test, feature = "test-support"))` の下。出力は下のコードブロック |
| (2) | contract の試験の実行 | `cargo test -p fandhe-silicon-contract --features test-support --lib stub_flow_tests` | 3 本とも `... ok`。最終行は `test result: ok. 3 passed; 0 failed; 0 ignored` から始まる |
| (3) | glue の feature と export の cfg、`cases.json` の行 | `grep -n -B1 'mod stub_flow;' wasm/crates/glue/src/lib.rs` と `grep -n 'stub-flow' wasm/crates/glue/Cargo.toml` と `grep -n '"id": "stub-flow' wasm/node/cases.json` | export は `cfg(feature = "stub-flow")` の下。feature の定義は 1 行で、`default` には入らない。`cases.json` に 4 行。出力は下のコードブロック |
| (4) | CI の run の結果 | `gh run view 47721152677 --json status,conclusion,headSha,jobs` | `status` は `completed`、`conclusion` は `success`、`headSha` は `1f5d4a3eab0fed297ed3fdd19eeaa6dbde8ec9d7`。`ci-complete` を含む全ジョブが `success`（`PR title` だけ `skipped`） |
| (5) | `make verify` ジョブ | `gh run view --job 146309401902 --log` | `make verify` の step に 3 本の `... ok`。出力は下のコードブロック |
| (6) | `hook script tests` ジョブ | `gh run view --job 146309402079 --log` | `make test-wasm-node-check` の `ok: 140` の 7 行。出力は下のコードブロック |
| (7) | `wasm32 build + size + node (ubuntu-24.04-arm)` ジョブ | `gh run view --job 146309402123 --log` | `make wasm-node-check` の stub-flow の 4 行が `match`、最終行は `summary: rows=154 match=154 mismatch=0 not-run=0`。`make wasm-verify` の clippy は `--all-features` で feature `stub-flow` を含む（`scripts/wasm-verify.sh` の 28・32 行） |
| (8) | `make wasm-size` の量が既定の組のまま | 同ジョブの `make wasm-size` の step と、2/3 の前の push の run `47716903119`（`deaa78ff`）の同じ step の `size:`・`file:` の行の `diff` と `git diff --stat e27197c3 1f5d4a3e -- scripts/wasm-size.sh` | 8 行とも `label=ok`・`limit=60000`・`exports=7/7`。2 つの run の `size:`・`file:` の 28 行（sha256 を含む）の `diff` は空。`scripts/wasm-size.sh` の差は空 |
| (9) | unsafe・依存の増減 0 | `git diff -U0 e27197c3 1f5d4a3e -- crates wasm scripts` から追加・削除の行の `unsafe` を数えた結果と、`git diff --stat e27197c3 1f5d4a3e -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/exec crates/upper crates/wasm-abi crates/contract/Cargo.toml wasm/deps-approved.toml wasm/Cargo.lock scripts/wasm-size.sh .github` | 数えた結果は `0`。`git diff --stat` の出力は空 |

```console
$ grep -nE '#\[test\]|#\[ignore|fn stub_flow' crates/contract/src/stub_flow_tests.rs
103:#[test]
104:fn stub_flow_u32_boundary_bits_match_cpu_reference() {
113:#[test]
114:fn stub_flow_f32_special_bits_match_cpu_reference() {
122:#[test]
123:fn stub_flow_empty_input_matches_cpu_reference() {
$ grep -n -B1 'mod stub_flow_tests' crates/contract/src/lib.rs
183-#[cfg(all(test, feature = "test-support"))]
184:mod stub_flow_tests;
$ grep -n -B1 'mod stub_flow;' wasm/crates/glue/src/lib.rs
155-#[cfg(feature = "stub-flow")]
156:mod stub_flow;
$ grep -n 'stub-flow' wasm/crates/glue/Cargo.toml
22:stub-flow = ["dep:fandhe-silicon-core", "fandhe-silicon-core/test-support"]
$ grep -n '"id": "stub-flow' wasm/node/cases.json
41:      "id": "stub-flow-empty",
49:      "id": "stub-flow-bits",
57:      "id": "stub-flow-empty-simd128",
65:      "id": "stub-flow-bits-simd128",
$ gh run view --job 146309401902 --log   # make verify の step
test stub_flow_tests::stub_flow_empty_input_matches_cpu_reference ... ok
test stub_flow_tests::stub_flow_f32_special_bits_match_cpu_reference ... ok
test stub_flow_tests::stub_flow_u32_boundary_bits_match_cpu_reference ... ok
$ gh run view --job 146309402079 --log   # make test-wasm-node-check の step
ok: 140 stub_flow_f32 reference must equal its input
ok: 140 both cargo builds enable stub-flow
ok: 140 stub_flow_f32 keeps the bit patterns
ok: 140 stub_flow_f32 nonzero return is a call failure
ok: 140 stub_flow_f32 unwritten output keeps the fill word
ok: 140 stub_flow_f32 missing export is a call failure
ok: 140 real cases hold the four stub_flow_f32 rows
$ gh run view --job 146309402123 --log   # make wasm-node-check の step
row: stub-flow-empty match
row: stub-flow-bits match
row: stub-flow-empty-simd128 match
row: stub-flow-bits-simd128 match
recount-summary: rows=139 zero=139 nonzero=0 uncompared=0
summary: rows=154 match=154 mismatch=0 not-run=0
$ gh run view --job 146309402123 --log   # make wasm-size の step
size: combo=release-scalar target=web label=ok gzip_bytes=14433 files=2 limit=60000 raw_bytes=40928 exports=7/7
size: combo=wasm-size-scalar target=web label=ok gzip_bytes=13804 files=2 limit=60000 raw_bytes=37652 exports=7/7
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | stub device の代表フローの単体試験 | #5300 |
| 2/3 | glue の試験用の feature と Node の照合 | #5301 |
| 3/3 | 完了の条件の確かめ | #5302 |

親 Issue は #726。
