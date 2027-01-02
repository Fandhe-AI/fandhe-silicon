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
同じ 17 ケースを成果物のバイト列から流す試験（`Route::Bytes`）は [metal-metallib-input](metal-metallib-input.md) に置く。

## 完了の条件の確かめ

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-979。ポインタのみ）。

時点のコミット: `23664f95`（試験を足した squash のコミット）。

| # | 確かめる項目 | 受ける試験・ファイル | 方法 | 結果 |
| - | ------------ | -------------------- | ---- | ---- |
| 1 | 試験の名前と呼ぶ部品の名前 | `crates/contract/src/metal_options_parity_device_tests.rs` | `git grep -n` | 出力 (1)。`mod precompiled`・`ScratchDir`・`build_libs`・`run_17_strict`・試験 `safe_metallib_runs_the_17_cases_with_zero_error` が 1 件ずつ |
| 2 | 行頭の `#[test]`・`#[ignore` の数と足した分 | 同ファイル | `git show` と `grep -c` | 出力 (2)。ファイル全体で `#[test]` は 20 → 21、`#[ignore` は 5 → 6。`precompiled` module の中は 2 → 3・2 → 3 |
| 3 | `#[ignore]` の文言 | 同ファイル | `grep -n`・`grep -c -F` | 出力 (3)。6 行すべてが同じ文言 |
| 4 | main の push の CI | `ci.yml` の run | `gh run list`・`gh run view` | 出力 (4)。全 job が success。macOS の job に足した試験が `ignored` で並ぶ |

出力 (1):

```text
$ git grep -n -E 'mod precompiled \{|struct ScratchDir|fn (build_libs|run_17_strict|safe_metallib_runs_the_17_cases_with_zero_error)\(' 23664f95 -- crates/contract/src/metal_options_parity_device_tests.rs
23664f95:crates/contract/src/metal_options_parity_device_tests.rs:1393:    mod precompiled {
23664f95:crates/contract/src/metal_options_parity_device_tests.rs:1410:        struct ScratchDir {
23664f95:crates/contract/src/metal_options_parity_device_tests.rs:1497:        fn build_libs(dir: &ScratchDir) -> Libs {
23664f95:crates/contract/src/metal_options_parity_device_tests.rs:1591:        fn safe_metallib_runs_the_17_cases_with_zero_error() {
23664f95:crates/contract/src/metal_options_parity_device_tests.rs:1626:        pub(super) fn run_17_strict(device: &dyn Device, route: &Route) -> Verdict {
```

出力 (2):

```text
$ git show 23664f95^:crates/contract/src/metal_options_parity_device_tests.rs | grep -c '^[[:space:]]*#\[test\]'
20
$ git show 23664f95:crates/contract/src/metal_options_parity_device_tests.rs | grep -c '^[[:space:]]*#\[test\]'
21
$ git show 23664f95^:crates/contract/src/metal_options_parity_device_tests.rs | grep -c '^[[:space:]]*#\[ignore'
5
$ git show 23664f95:crates/contract/src/metal_options_parity_device_tests.rs | grep -c '^[[:space:]]*#\[ignore'
6
$ git show 23664f95^:crates/contract/src/metal_options_parity_device_tests.rs | sed -n '/^    mod precompiled {/,/^    mod checked {/p' | grep -c '^[[:space:]]*#\[test\]'
2
$ git show 23664f95:crates/contract/src/metal_options_parity_device_tests.rs | sed -n '/^    mod precompiled {/,/^    mod checked {/p' | grep -c '^[[:space:]]*#\[test\]'
3
$ git show 23664f95^:crates/contract/src/metal_options_parity_device_tests.rs | sed -n '/^    mod precompiled {/,/^    mod checked {/p' | grep -c '^[[:space:]]*#\[ignore'
2
$ git show 23664f95:crates/contract/src/metal_options_parity_device_tests.rs | sed -n '/^    mod precompiled {/,/^    mod checked {/p' | grep -c '^[[:space:]]*#\[ignore'
3
```

出力 (3):

```text
$ git show 23664f95:crates/contract/src/metal_options_parity_device_tests.rs | grep -n 'ignore = '
1362:    #[ignore = "touches the Metal device; run only in a dedicated device session"]
1565:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
1577:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
1590:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
1680:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
1703:        #[ignore = "touches the Metal device; run only in a dedicated device session"]
$ git show 23664f95:crates/contract/src/metal_options_parity_device_tests.rs | grep -c -F '#[ignore = "touches the Metal device; run only in a dedicated device session"]'
6
```

出力 (4):

```text
$ git merge-base --is-ancestor 23664f95 0970f0ecceadd17ee4ed1b1db60e508f1a9cf6cd; echo $?
0
$ gh run list --branch main --event push --commit 0970f0ecceadd17ee4ed1b1db60e508f1a9cf6cd --workflow ci.yml --json databaseId --jq '.[].databaseId'
47880266884
$ gh run view 47880266884 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
0970f0ecceadd17ee4ed1b1db60e508f1a9cf6cd
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view 47880266884 --job 146843380143 --log | grep -oE 'metal_options_parity_device_tests::[a-z_:0-9]+ \.\.\. (ok|ignored)' | sort -u | wc -l
21
$ gh run view 47880266884 --job 146843380143 --log | grep -oE 'metal_options_parity_device_tests::[a-z_:0-9]+ \.\.\. ignored' | sort -u | wc -l
6
$ gh run view 47880266884 --job 146843380143 --log | grep -oE 'metal_options_parity_device_tests::device::precompiled::safe_metallib_runs_the_17_cases_with_zero_error \.\.\. (ok|ignored)' | sort -u
metal_options_parity_device_tests::device::precompiled::safe_metallib_runs_the_17_cases_with_zero_error ... ignored
$ gh run view 47880266884 --job 146843080443 --log | grep -oE 'metal_options_parity_device_tests::[a-z_:0-9]+ \.\.\. (ok|ignored)' | sort -u | wc -l
15
```

run 47880266884 は `23664f95` を祖先に持つ main の push の run。macOS の job で足した試験が `ignored` で並び、Linux の job には `device` module が入らず 15 本になる。device の要る試験は流していない。
