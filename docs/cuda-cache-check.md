# CUDA の背後実装の成果物キャッシュの照合（TASK-539）の所在と本リポの現状

TASK-539 の作業のうち、`CudaC` のカーネルから NVRTC で作った PTX を core の成果物キャッシュ（`CacheStore`・`Ledger`）に通し、破損・キーの書き換え・オプションの追加を拒否したうえで、作り直した PTX を `PipelineInput::Ptx` で投入する試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-539。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| キャッシュの入れ物・エントリ・台帳 | `crates/core/src/artifact_cache.rs`（`CacheStore`・`CacheEntry`・`Ledger`・`LoadOutcome`・`RejectReason`）。[artifact-cache-check](artifact-cache-check.md) | 同左 |
| `CudaC` と `Ptx` のキー | `crates/contract/src/backend_cuda.rs` の `ComputeOps::pipeline_cache_key` の実装 | [cuda-pipeline-cache-key](cuda-pipeline-cache-key.md) |
| `Ptx` の入力のパイプラインの投入 | [cuda-ptx-run](cuda-ptx-run.md) | 同左 |
| PTX の命令の数え上げ | `crates/core/src/ptx_search.rs`。[ptx-instruction-search](ptx-instruction-search.md) | 同左 |
| 試験 | `crates/contract/src/cuda_cache_check_device_tests.rs`（契約の crate の単体試験のビルドの中の module） | 下の「試験（1/2）」 |

## 試験（1/2）

module は `crates/contract/src/lib.rs` で、単体試験のビルドの `backend-cuda`・`native-blocking-wait`・`test-support` の feature の組で有効になる。試験が `CacheStore` と `Ledger` を持ち、補助の `load_and_run` が `CacheStore::load` の `Hit` のエントリのバイト列を `Ledger::record` に通してから `Ptx` で `create_pipeline` に渡し、1 回投入して `wait_blocking` の後に出力を読む。`Rejected` のときは `create_pipeline` を呼ばない。

入力は 8 要素の 3 本の列 `a`・`b`・`c` で、カーネル（入口 `mul_add_main`）は `i < n` の `i` に `out[i] = a[i] * b[i] + c[i]` を書く。`n` は slot 4 の 4 バイトの定数で、slot 0〜3 が `a`・`b`・`c`・`out` のバッファ。先頭の要素は `a = b = 0x3f800800`（`1 + 2^-12`）、`c = 0xbf801000`（`-(1 + 2^-11)`）で、期待のビット列は積と和を 1 回の丸めでまとめる側（`f32::mul_add`）が `0x33800000`、積を丸めてから足す側（`a * b + c`）が `0x00000000`。

NVRTC に渡すオプションは、基準が `--gpu-architecture=compute_121` の 1 件、変えた側がその末尾に `--fmad=false` を足した 2 件で、どちらも `CompileOptions` の `options` に列のまま渡す。device の `CudaC` のキー `K` は、`options_hash` が基準のオプションのハッシュ、`compiler_version` が `nvrtc 13.0` のハッシュであることを試験の最初に照らす。変えた側のキー `K'` は `K` の `options_hash` だけを `--gpu-architecture=compute_121` と `--fmad=false` を改行でつないだ字句のハッシュに替えたもの。

device に触らない試験（`pure_tests`）:

| 試験 | 照らす値 |
| ---- | -------- |
| `breaking_keeps_the_length_and_ascii_and_changes_the_bytes` | 壊す補助は長さと ASCII を保ち、元と違うバイト列を返す。長さ 4 未満でも元と違う |
| `rewriting_one_field_changes_only_that_field_of_the_key` | `compiler_version`・`target`・`driver_version`・`options_hash` の 1 欄の書き換えは、その欄だけが違うキーを返す。`options_hash` の書き換えは変えた側のオプションの列のハッシュ |
| `the_head_element_separates_the_fused_and_the_rounded_products` | 先頭の要素の 2 つの期待のビット列が `0x33800000` と `0x00000000` |
| `the_kernel_source_has_no_explicit_fused_operation` | カーネルの字句に `fma` と `pragma` が無く、入口の宣言が 1 つ |

device の要る試験（`device`）。どれも本体を別のスレッドで流して 30 秒で打ち切り、1 回の投入の完了を 10 秒まで待つ。確保したバッファは成否に関わらず解放する:

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_broken_ptx_entry_is_rejected_and_the_rebuilt_one_runs_the_same` | `CacheStore::insert`・`load`、`CacheEntry::from_parts`、`Ledger::record`・`len`・`contains`、`Device::compute` の `create_pipeline`（`Ptx`）、`Device::queue` の `dispatch_ex`・`submit`・`wait_blocking`・`poll` | 基準の PTX を入れて投入し、台帳は 1 件。同じキーと元の SHA-256 で `break_bytes` のバイト列を持つエントリに替えると、`load(K)` が `Rejected(HashMismatch)` を返し、台帳は 1 件のまま。NVRTC をもう一度呼んだ PTX は基準とバイトで等しく、入れ直して投入した出力のビット列は基準と等しい。台帳は 2 件で、壊したバイト列の SHA-256 は含まず、元の SHA-256 は含む |
| `a_rewritten_key_field_is_rejected_and_the_rebuilt_one_runs_the_same` | 上と同じ口 | 基準を投入して台帳は 1 件。`compiler_version`・`target`・`driver_version` の欄ごとに、その欄を書き換えたキーで基準の PTX を入れた新しい入れ物を作り、`load(K)` が `Rejected(KeyMismatch)` を返して台帳の件数が動かない。NVRTC をもう一度呼んだ PTX の sha256 は基準と等しく、`K` で入れて投入した出力のビット列は基準と等しい。台帳は欄ごとに 1 件ずつ増える |
| `an_added_option_changes_only_the_options_hash_and_selects_its_own_ptx` | 上と同じ口 | `K'` は `options_hash` 以外が `K` と等しく、`options_hash` は `K` と違う。基準の PTX だけを入れた入れ物の `load(K')` は `Rejected(KeyMismatch)`、台帳は 0 件。`--fmad=false` を足して作った PTX の sha256 は基準と違い、`K'` で入れた後は `load(K')` と `load(K)` がそれぞれの PTX のバイト列を返す。`K` の投入の出力のビット列は `f32::mul_add` で作った期待と、`K'` の出力は `a * b + c` で作った期待と等しい |

device の要る試験が標準出力へ出す行:

| 行 | 内容 |
| -- | ---- |
| `ptx options=<オプションの列を空白でつないだ字句> sha256=<64 桁> fused=<数>` | PTX のテキストの sha256 と、根が `fma` か `mad` で部分に `f32` を持つ命令の数（`ptx_search`） |
| `output options=<オプションの列> bits=<8 桁の 16 進をコンマでつないだ列>` | 出力の要素ごとのビット列 |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/src/cuda_cache_check_device_tests.rs` |
| feature | `backend-cuda`・`native-blocking-wait`・`test-support` |
| `#[ignore]` | `requires a CUDA device` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda,native-blocking-wait,test-support --lib cuda_cache_check_device_tests
```

4 件が通り、3 件が `ignored` と数えられる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | 成果物キャッシュの照合の device の要る試験を ignore 付きで足す | #5033 |
