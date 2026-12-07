# Metal の metallib の経路の 17 ケース（TASK-979）の所在と本リポの現状

TASK-979 の作業のうち、metallib の経路で 17 ケースを流して CPU の参照と比べる device の要る試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-979。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| ファイル | `crates/contract/src/metal_options_parity_device_tests.rs`（契約の crate の単体試験のビルドの中の module） | ファイルの有無 |
| module の有効条件 | 単体試験のビルドの `backend-metal`・`test-support` の feature の組（`crates/contract/src/lib.rs`） | `lib.rs` の `cfg` |
| `device::precompiled` module | macOS で `native-blocking-wait` と `artifact-inspection` を有効にしたビルドだけ | 同ファイルの `cfg` |
| `#[ignore]` の文言 | `#[ignore = "touches the Metal device; run only in a dedicated device session"]` | 同ファイルの `#[ignore` |

## 試験

試験は `device::precompiled` module にあり、本体の上限は 600 秒、1 回の投入の完了の待ちは 60 秒。
device の取得に失敗したときは `run failed: step=request kind=…` の文言を出して `Mismatch` を返す。
作業用のディレクトリは一時のディレクトリの下に作り、`Drop` で中身ごと消える。

| 項目 | 内容 |
| ---- | ---- |
| 試験の名前 | `safe_metallib_runs_the_17_cases_with_zero_error` |
| metallib の作り方 | GEMM・Relu・Top-k の 3 つの MSL を `.metal` に書き、`xcrun -sdk macosx metal -c -fmetal-math-mode=safe` で `.air` を作り、`xcrun -sdk macosx metallib` で `.metallib` にまとめる。`.metal` と `.air` は消す。`xcrun` が失敗したら panic する |
| 呼ぶ口 | `Device::artifact_hooks()` の `create_pipeline_checked_from_metallib`（hooks が無ければ `run failed: step=hooks kind=no-hooks`）・`dispatch_checked`・`submit`・`wait_blocking`・`poll`・`download_blocking`・`free` |
| 出す行の形 | `output case=<名前> len=<数> sha256=<64 桁> bytes=<16 進>`・`errors case=<名前> compared=<数> bit_mismatch=<数> max_abs=<数> max_rel=<数>`・`alloc case=<名前> bytes=<数>`・`alloc max_bytes=<数>`・`cases matched=<数>/<数>`。失敗したケースは `case=<名前> <エラー>` |
| `Match` の条件 | 17 ケースすべてで CPU の参照との `compare` が一致し、誤差の 3 つの値（`bit_mismatch`・`max_abs`・`max_rel`）がすべて 0 |

17 ケースを流す関数 `run_17_strict(device, route)` と行を作る部品は、`Route::Precompiled` を渡して呼ぶ。
その動きと部品は [metal-checked-parity-run.md](metal-checked-parity-run.md) に置く。
