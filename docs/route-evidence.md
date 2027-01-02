# 経路の突き合わせの道具の所在（TASK-922）

返した経路と、呼び出しの後に読んだ値を突き合わせて 1 回ごとに一致・不一致を出す、試験用の純粋関数の所在と、本リポの現状の事実をまとめる。
決定の記録は private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-922（親の Issue は #866）。

## 本リポの現状の事実

記録時点の commit は `5e75fcc`（`origin/main`）。

| 項目 | 事実 | コマンド |
| ---- | ---- | -------- |
| 所在 | `crates/core/src/route_evidence.rs` | `ls crates/core/src/route_evidence.rs` |
| 有効になる条件 | feature `test-support` の裏にだけ公開される | `grep -n -B1 'pub mod route_evidence' crates/core/src/lib.rs` |
| 依存 | core の中の `hash`（`sha256_bytes`）だけ。exec・device・buffer の型を受けない | `grep -n '^use' crates/core/src/route_evidence.rs` |
| unsafe | なし（core は `#![forbid(unsafe_code)]`） | `grep -n forbid crates/core/src/lib.rs` |

## 値の型と 1 回の呼び出しの照合（1/4）

### 公開の項目

| 項目 | 内容 |
| ---- | ---- |
| `MARKER_NATIVE` / `MARKER_GPU_EMULATED` / `MARKER_CLEAR` | 印の値の期待。それぞれ `0x4E`・`0x47`・`0` |
| `SENTINEL_BYTE` | 出力の列に埋めるバイト `0xA5` |
| `ReportedRoute` | `Native`・`GpuEmulated`・`Cpu`。経路なしは `Option<ReportedRoute>` の `None` |
| `RunCounts` | 呼び出しの前または後に読んだ回数の組（`native`・`gpu_emulated`・`cpu`・`probe`） |
| `ArtifactDigests` | `Native` と `GpuEmulated` の成果物の SHA-256 の組。`new`・`from_artifacts`・getter 2 つ |
| `CallEvidence` | 1 回の呼び出しの後に読んだ値（`marker`・`before`・`after`・`output`・`artifact`） |
| `CallCheck` | 照合の結果。`marker()`・`counts()`・`output()`・`artifact()`・`probe_runs()`・`is_match()` |
| `EvidenceError` | `EmptyOutput`・`CountsDecreased`・`SameArtifactDigest`。`Display` は固定の英語の文言 |
| `fill_sentinel` / `is_untouched` | 出力の列を `0xA5` で埋める / 全バイトが `0xA5` なら真（空の列は真） |
| `check_call` | 返した経路と `CallEvidence` を突き合わせて `Result<CallCheck, EvidenceError>` を返す |

### 経路ごとの期待

| 返した経路 | 印の値 | 回数の差（`native`, `gpu_emulated`, `cpu`） | 出力の列 | 成果物（`artifacts` が `Some` のとき） |
| ---------- | ------ | ------------------------------------------- | -------- | -------------------------------------- |
| `Some(Native)` | `MARKER_NATIVE` | (1, 0, 0) | `is_untouched` が偽 | `Some(native の SHA-256)` |
| `Some(GpuEmulated)` | `MARKER_GPU_EMULATED` | (0, 1, 0) | `is_untouched` が偽 | `Some(gpu_emulated の SHA-256)` |
| `Some(Cpu)` | `MARKER_CLEAR` | (0, 0, 1) | `is_untouched` が偽 | `None` |
| `None` | `MARKER_CLEAR` | (0, 0, 0) | `is_untouched` が真 | `None` |

- `probe` の差は `probe_runs()` に入り、`counts()` の判定には入らない
- `artifacts` が `None` なら `artifact()` は `None`（比べない）で、`is_match()` は成果物を除いた 3 つで決まる
- 値の不一致は `Ok` の `CallCheck` の `false` で返り、`Err` にならない

### `Err` になる入力

| 入力 | 戻り値 |
| ---- | ------ |
| `output` が空 | `Err(EmptyOutput)` |
| `after` の欄（`probe` を含む）のどれかが `before` より小さい | `Err(CountsDecreased)` |
| `ArtifactDigests::new` / `from_artifacts` の 2 つの SHA-256 が等しい | `Err(SameArtifactDigest)` |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --features test-support --lib route_evidence
```

## 呼び出しの数え上げと試験の枠への受け渡し（2/4）

`CallCheck` を呼び出しの列として数える型 `EvidenceTally` を足した。この節の後の module は core の中の `test_frame`（`RunResult`・`Verdict`・`IndeterminateReason`）も使う（`grep -n '^use' crates/core/src/route_evidence.rs`）。

### 公開の項目

| 項目 | 内容 |
| ---- | ---- |
| `EvidenceTally` | 数え上げ。`new`・`record`・`record_call`・getter 9 個・`run_result` |
| `EvidenceError::TallyOverflow` | 数え上げの欄があふれたときの `Err`。`Display` は固定の英語の文言 |

### 数える欄

| 欄 | 1 増えるとき |
| -- | ------------ |
| `calls` | `record` ごとに必ず |
| `matched` / `mismatched` | `is_match()` が真 / 偽 |
| `marker_mismatches` / `count_mismatches` / `output_mismatches` | `marker()` / `counts()` / `output()` が偽 |
| `artifact_mismatches` | `artifact()` が `Some(false)` |
| `artifact_not_compared` | `artifact()` が `None`（`matched` にも数える） |
| `probe_runs` | `probe_runs()` の値を足す（一致・不一致の判定には入らない） |

### `run_result` の結果

| 数え上げ | 結果 |
| -------- | ---- |
| `calls` が 0 | `RunResult::Indeterminate(IndeterminateReason::EvidenceMissing)` |
| `mismatched` が 1 以上 | `RunResult::Verdict(Verdict::Mismatch)` |
| それ以外 | `RunResult::Verdict(Verdict::Match)` |

### `Err` になる入力

| 入力 | 戻り値 |
| ---- | ------ |
| 欄のどれかがあふれる | `Err(TallyOverflow)`。数え上げは変わらない |
| `record_call` に渡した値が `check_call` の `Err` になる | その `Err` をそのまま返す。数え上げは変わらない |

### 対応するテスト（`crates/core/tests/route_evidence_check.rs`）

| 試験 | 確かめる動き |
| ---- | ------------ |
| `all_routes_match` | 4 つの経路の一致を数えると 4 件の一致で `Verdict(Match)` |
| `one_injected_mismatch_is_detected` | 経路 × 値の全組で 1 件の食い違いが、その値の欄にだけ数えられ `Verdict(Mismatch)` |
| `probe_runs_are_counted_apart` | 試しの実行の回数は合計にだけ入り、一致のまま |
| `artifact_not_compared_is_counted` | 成果物を比べない呼び出しは一致と比べなかった欄に数える |
| `input_errors_are_not_counted` | 空の出力・回数の減少・同じ SHA-256 で `Err`、数え上げは不変 |
| `empty_tally_is_indeterminate` | 0 件は `Indeterminate(EvidenceMissing)` |
| `tally_overflow_keeps_counts` | あふれで `Err(TallyOverflow)`、数え上げは不変 |
| `labels_through_the_frame` | `judge` の本体から返して 0 件は判定不能、一致のみは `Label::Ok`、不一致 1 件で `Label::Ng` |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --features test-support --lib route_evidence
cargo test -p fandhe-silicon-core --features test-support --test route_evidence_check
```

## 下-2 の経路の報告と模擬の呼び出しの突き合わせ（3/4）

exec の統合テスト `crates/exec/tests/route_evidence_calls.rs` が、下-2 の公開のパスが返した経路の報告と、試験の中の模擬の実行関数が作った値を `check_call`／`EvidenceTally` で突き合わせる。`crates/exec/Cargo.toml` と exec のライブラリのコードは変えていない。

### 使う公開のパス

| 経路 | 報告の取り方 |
| ---- | ------------ |
| 経路なし | 4 つの入口（`f16_fma`・`subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add`）の `Ok(Outcome::Unavailable { report })` の `report.route`（`Scripted::answering` の `Unsupported`・理由なしと `Exec::deny_by_default`） |
| 経路が決まる | `Exec::query_route` の `route`（`F16Fma`・`SubgroupSumU32`） |
| feature `fault-injection` | `Exec::inject_denormal(op, route, DenormalInjection::Preserve)` の後の `query_route`（`SubgroupSumF32`・`AtomicAdd`） |

### 模擬の実行が作る値

試験の中の関数が、返った経路を実行したとして値を作る。

| 経路 | 印の値 | 増やす回数の欄 | 出力の列 | 成果物の SHA-256 |
| ---- | ------ | -------------- | -------- | ---------------- |
| `Native` | `MARKER_NATIVE` | `native` | 番兵と違う値を書く | `native()` |
| `GpuEmulated` | `MARKER_GPU_EMULATED` | `gpu_emulated` | 番兵と違う値を書く | `gpu_emulated()` |
| `Cpu` | `MARKER_CLEAR` | `cpu` | 番兵と違う値を書く | なし |
| 経路なし | `MARKER_CLEAR` | なし | 書かない | なし |

食い違わせる 4 通り（引数で 1 つを選ぶ）。

| 食い違い | 変えるもの |
| -------- | ---------- |
| `Marker` | 別の経路の印の値 |
| `Counts` | 返した経路と別の経路の欄に +1 |
| `Output` | 経路があれば出力を書かない（経路なしは 1 バイトを書き換える） |
| `Artifact` | 別の成果物の SHA-256 |

### 対応するテスト（`crates/exec/tests/route_evidence_calls.rs`）

| 試験 | 確かめる動き |
| ---- | ------------ |
| `unavailable_entries_match_without_writes` | 4 入口の経路なしの報告が 4 件の一致に数えられ、食い違い 4 通りがそれぞれ対応する欄に 1 件 |
| `queried_routes_match_simulated_runs` | `query_route` の 3 経路 × 2 操作が 6 件の一致に数えられ、全組の食い違いが対応する欄に 1 件 |
| `tally_labels_through_the_frame` | 一致だけで `Label::Ok`、不一致 1 件で `Label::Ng` |
| `injected_routes_match_simulated_runs` | 差し込み後の 3 経路 × 2 操作で同じ突き合わせ（feature `fault-injection` のときだけ流れる） |

### 確かめ方

```text
cargo test -p fandhe-silicon-exec --test route_evidence_calls
cargo test -p fandhe-silicon-exec --features fault-injection --test route_evidence_calls
```

## 完了の条件の確かめ（4/4）

4/4（#6010）で、経路の突き合わせの道具について本リポで観測できる事実だけを記録する。対応する作業は `docs/spec/05-tasks.md` の TASK-922（ポインタのみ）。GPU の実機の無い Linux で実行した。件数は実測で、コードと試験は変えていない。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 1 回の呼び出しの照合 | `cargo test -p fandhe-silicon-core --features test-support --lib route_evidence` | 15 passed; 0 failed; 0 ignored（220 filtered out） |
| (2) | 数え上げと 1 件の不一致の検出 | `cargo test -p fandhe-silicon-core --features test-support --test route_evidence_check` | 8 passed; 0 failed; 0 ignored。`test one_injected_mismatch_is_detected ... ok`、`test labels_through_the_frame ... ok` |
| (3) | 下-2 の報告との突き合わせ（模擬の呼び出し） | `cargo test -p fandhe-silicon-exec --test route_evidence_calls`、`cargo test -p fandhe-silicon-exec --features fault-injection --test route_evidence_calls` | 順に 3 passed、4 passed。どちらも 0 failed; 0 ignored。後者で増えるのは `test injected::injected_routes_match_simulated_runs ... ok` の 1 本 |
| (4) | 置き場と有効になる条件・依存・unsafe・差分 | `grep -n 'route_evidence' crates/core/src/lib.rs`、`cargo metadata --no-deps --format-version 1` の `fandhe-silicon-core` の依存、`grep -rc unsafe crates/core/src/route_evidence*`、`git diff --stat f4b9d8f -- Cargo.lock deps-approved.toml crates/exec/Cargo.toml` | 1 つ目は 33 行（`//!`）と 92 行（`pub mod route_evidence;`。直前の 91 行は `#[cfg(feature = "test-support")]`）。依存は 0 件（出力 `[]`）。`unsafe` の数は `crates/core/src/route_evidence.rs` が 0。`f4b9d8f` は `3799efb` の親で、`git diff --stat` の出力は空 |
| (5) | 公開名・公開 API の検査 | `make public-api-check`、`make public-name-check` の `scanned: crate=fandhe_silicon_core` の行 | 2 つとも終了コード 0。`public-api-check`: production の `public_items=4174`・all-features の `public_items=9121`、2 行とも `wgpu_type_refs=0 wgpu_other_refs=0`。`public-name-check`: production の `public_items=3714 named_items=1530`・all-features の `public_items=8121 named_items=3093`、2 行とも `name_hits=0` |
| (6) | wasm32 | `cargo check -p fandhe-silicon-core --tests --all-features --target wasm32-unknown-unknown`、`cargo check -p fandhe-silicon-exec --tests --features fault-injection --target wasm32-unknown-unknown` | 2 つとも終了コード 0 |

補い: 上の表 (5) の core の production の値は、`docs/exec-fault-injection.md` の「完了の条件の確かめ（6/6）」の (6) に載る core の production の値（`public_items=4174`、`public_items=3714 named_items=1530`）と同じ数。(3) の `injected` の試験は feature `fault-injection` のときだけ流れる。

確かめた時点は、main のコミット `7ee1c36` と、`docs/spec` の gitlink `8e2bc9c0d89ce5c106b6d722cfd630cb393ebf45`。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-922）。

## 段の表

| 段 | Issue | 題 |
| -- | ----- | -- |
| 1/4 | #6007 | feat(core): TASK-922 の 1/4 経路の突き合わせの値と 1 回の呼び出しの照合 |
| 2/4 | #6008 | feat(core): TASK-922 の 2/4 呼び出しの数え上げと試験の枠への受け渡し |
| 3/4 | #6009 | test(exec): TASK-922 の 3/4 下-2 の経路の報告と模擬の呼び出しの突き合わせ |
| 4/4 | #6010 | docs: TASK-922 の 4/4 完了の条件の確かめ |

## 今の値の補い（base 2373576）

記録時点の表と既存の節は書き換えない。以下は base `2373576` で観測した今の値。

- 「本リポの現状の事実」の記録時点の commit `5e75fcc`: 1/4（PR #7953）のマージのコミットは `3799efb` で、その親は `f4b9d8f`（`git log --format='%h %p %s' --grep=7953 -3` の出力は `3799efb f4b9d8f feat(core): TASK-922 の 1/4 ...`）。
- 同じ表の「依存」の行: 今の module の `use` は 2 行で、`use crate::hash::sha256_bytes;` と `use crate::test_frame::{IndeterminateReason, RunResult, Verdict};`。core の中の `hash` に加えて `test_frame` も使う（2/4 の節の記述のとおり）。exec・device・buffer の型は受けないまま。

```text
grep -n '^use' crates/core/src/route_evidence.rs
```

- 1/4 の公開の項目の表に無い `EvidenceError::as_str`: `pub fn as_str(&self) -> &'static str`（`crates/core/src/route_evidence.rs` の 65 行目）。固定の英語の文言を返し、入力の値は含まない。`Display` はこの文字列を書き出す。`EvidenceError` の値は `EmptyOutput`・`CountsDecreased`・`SameArtifactDigest`・`TallyOverflow` の 4 つ（表の 3 つに `TallyOverflow` が 2/4 で加わった）。
- 3/4 の「模擬の実行が作る値」の表の「番兵」: 番兵のバイト `0xA5`（`SENTINEL_BYTE`）と読む。
- 4/4 の冒頭の実行環境の記述: GPU の無い Linux と読む。
- 頁の末尾の「段の表」は `## 段の表` の節として本頁にある（`grep -n '^## 段の表' docs/route-evidence.md`）。`CLAUDE.md` と `README.md` の頁の行に「段の表」を加えた。

## Metal の device で読み戻した値の突き合わせ

契約の crate の単体試験（`crates/contract/src/metal_native_kernel_device_tests.rs`。TASK-922 のポインタ）が、N・G のカーネルを Metal の device で走らせ、読み戻した値を `EvidenceTally` に数える。投入の門が開くのは単体試験のビルドだけで、製品のコードは変えていない。

### 走らせる呼び出し

`f16_fma`・`subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add` のそれぞれで、`n = 257`・`m = 64`（`m` は `atomic_add` だけが使う）の呼び出しを `Native` と `GpuEmulated` で 1 回ずつ行い、要素数を 1 つ多くした断られる要求を 1 回送る。

### 突き合わせに使う値

| 値 | 取り方 |
| -- | ------ |
| 返した経路 | `run` が `Ok` なら呼んだ経路、`Err` なら経路なし |
| 印の値 | 呼び出しの後に読んだ印のバッファの 4 バイト |
| 投入の回数 | 呼び出しの前後に空の記録を投入し、2 つの `SubmitToken::sequence` の差から 1 を引く。呼んだ経路の欄に入れる |
| 出力の列 | 出力のバッファのうち、カーネルが書く範囲。後ろの余白は道具に渡さず、試験が別に見る |
| 成果物の SHA-256 | 比べない（2 つの経路のカーネルは同じ MSL のソースにある） |

- 走った呼び出し 8 件と断られた呼び出し 4 件の 12 件が一致で、`Verdict::Match` になることを求める
- 操作ごとに、`Native` の値の印だけを同じ操作の `GpuEmulated` で読んだ印に替えて別の `EvidenceTally` に数え、印の欄だけの不一致 1 件と `Verdict::Mismatch` を求める
- `Native` が `Unsupported` を返す device では、能力の段階が走らせる水準でないことを確かめて経路なしとして数える。`GpuEmulated` が断られたら試験は失敗する

### 試験の名前

| 試験 | device |
| ---- | ------ |
| `metal_native_kernel_device_tests::device::route_evidence_matches_the_values_read_back_from_the_device` | 要る（macOS。`#[ignore]`） |
| `metal_native_kernel_device_tests::pure_tests` の `each_read_back_value_flips_only_its_field`・`a_refused_call_expects_no_marker_submission_or_write`・`the_marker_of_the_other_route_is_counted_as_one_mismatch`・`submissions_between_excludes_the_closing_empty_submission`・`sentinel_and_marker_values_agree_with_the_evidence_tool` | 要らない |

4 つの回数の欄のどれが減っても `CountsDecreased` になることは、`crates/core/tests/route_evidence_check.rs` の `each_run_count_decrease_is_rejected` が確かめる。

### 流し方

```text
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,native-blocking-wait --lib metal_native_kernel_device_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,native-blocking-wait --lib -- --ignored --exact metal_native_kernel_device_tests::device::route_evidence_matches_the_values_read_back_from_the_device --test-threads=1
```

1 行目は device の要らない試験、2 行目は macOS で device の要る試験 1 本を流す。
