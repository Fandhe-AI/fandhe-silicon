# GEMM から部分 Top-k へ渡す連鎖の観測の確かめ（TASK-998）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-998。親 Issue は #1386。

## 連鎖の入力と 2 通りのスコアの 3 指標の試験（1/4）

この節の試験は #14735（PR #21958）。

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 試験のファイル | `crates/contract/tests/cpu_ops_chain_observation.rs`（`Cargo.toml` の `[[test]]` に `required-features = ["cpu-ops", "test-support"]`） |
| 呼ぶ口 | `fandhe_silicon_contract::cpu_ops` の `CpuOps::gemm_scalar`・`CpuOps::gemm_simd`・`CpuOps::topk_partial_scalar`。型は `DefaultCpuOps`。所在の頁は `docs/cpu-ops.md`（TASK-1351・TASK-1352 のポインタ） |
| 入力 | `SplitMix64::new(GEMM_INPUT_SEED)` を、`GemmGateRow::Odd37x41x53` の `b_offset() + b_len()`（143,398）まで `skip` する。その位置から `next_signed_unit_f32()` で query を 128 件、続けて matrix を 20,000 × 128 件（行優先）作る。`GemmGateRow` の所在は TASK-1005 のポインタ |
| 連鎖 | `gemm(matrix, query, 20_000, 128, 1)` の出力 20,000 件を、そのまま `topk_partial_scalar(.., 64, ..)` へ渡す |
| 4 レーンの参照 | 試験の中の `four_lane_scores`。各行で 4 レーンに `mul_add` で積み、`(l0 + l1) + (l2 + l3)` で足す。式は `docs/cpu-ops-gemm-neon-rules.md` の `Form::Lanes` と同じ |
| 比べ | `compare_f32`（`T1`）、`reference_topk_f32`・`compare_topk`（TASK-24 のポインタ） |
| 関連の頁 | `docs/cpu-ops-gemm-neon-rules.md`（TASK-2446）・`docs/cpu-ops-topk-order.md`（TASK-2450） |

### 補助の関数

- `three_indices`: 次の 3 つを返す。
    - (i) 位置ごとのスロットの一致の件数
    - (ii) スロットの集合の対称差の件数（`BTreeSet` の `symmetric_difference`）
    - (iii) スコアの `to_bits()` の位置ごとの一致の件数
- `max_abs_diff`: 2 つの列の差の絶対値の最大を返す。

### 試験

| 試験 | cfg | 期待 |
| ---- | --- | ---- |
| `chain_input_has_the_recorded_shape` | なし | query の長さが 128、matrix の長さが 2,560,000、全要素が有限、読み始めの位置が 143,398 |
| `four_lane_scores_differ_from_scalar_scores_by_rounding` | 本体の `cfg!` が 2 つ。`all(target_arch = "wasm32", target_feature = "simd128")` では `gemm_simd` のビット一致の確かめを流さずに終える。`all(target_arch = "aarch64", target_feature = "neon")` が `gemm_simd` の期待を選ぶ | scalar と 4 レーンを `compare_f32(.., T1)` で比べると `compared()` が 20,000 で `is_match()`。ビットの違う要素がある。差の最大が `5.722046e-6`。`gemm_simd` は、neon が有効な aarch64 では 4 レーンの参照とビットまで一致し、それ以外（wasm32 の simd128 を除く）では `gemm_scalar` とビットまで一致する |
| `chain_three_indices_at_k64` | なし | k=64 の 3 指標が `(64, 0, 11)`。2 つの結果は、どちらも同じスコア列に対する `reference_topk_f32` と `compare_topk` で一致する。scalar のスコアの 64 番目と 65 番目の差が、差の最大の 1000 倍より大きい |
| `three_indices_detect_a_swap_and_a_replacement` | なし | 自分自身との比べは `(64, 0, 64)`。先頭 2 件を入れ替えた写しとの比べは (i)・(ii) が `(62, 0)`。最後の 1 件のスロットを `u32::MAX` に替えた写しとの比べは (ii) が 2 |

### 値

| 値 | 中身 | 出どころの試験 |
| -- | ---- | -------------- |
| 2 つのスコア列の差の最大 | `5.722046e-6` | `four_lane_scores_differ_from_scalar_scores_by_rounding` |
| k=64 の 3 指標 | 位置ごとのスロットの一致 64/64・上位集合の差 0 件・スコアのビット列の一致 11/64 | `chain_three_indices_at_k64` |
| k=64 の境界の差 | 64 番目と 65 番目のスコアの差は、差の最大の 1000 倍（`5.722046e-3`）より大きい。試験が固定しているのはこの不等式だけ | `chain_three_indices_at_k64` |

## 境界の差を小さくした入力の試験（2/4）

この節の試験は #14736（PR #21962）。

### 補助の関数

この節の試験だけが使う。

- `top_k_of`: 上位の件数 `k` を受けて `topk_partial_scalar` を呼ぶ。
- `slot_order`: スロット番号を、スコアの降順（`total_cmp`）、同点はスロット番号の昇順に並べる。
- `sets_differ_at`: 2 つの列の先頭 `k` 件のスロットの集合が違う `k` を、昇順に集める。

### 試験

| 試験 | cfg | 期待 |
| ---- | --- | ---- |
| `boundary_gap_below_rounding_changes_the_top_set` | なし | 集合が変わる `k` の列が 11 件。k=2177 で `three_indices` が `(2176, 2, 403)`、scalar の側だけにあるスロットが 39、4 レーンの側だけにあるスロットが 15994。k=2177 の境界の差が `9.536743e-7` で、`1.0e-6` より小さく、差の最大より小さい。k=64 では (ii) が 0 |

### 値

| 値 | 中身 |
| -- | ---- |
| 集合が変わる `k` | `2177, 2286, 3196, 3399, 3745, 7106, 12740, 13794, 14864, 16123, 18945`（11 件。64 を含まない） |
| k=2177 | 集合の差 2（scalar の側だけにスロット 39、4 レーンの側だけにスロット 15994）・位置ごとのスロットの一致 2176・スコアのビット列の一致 403・境界の差 `9.536743e-7` |

## 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features test-support --test cpu_ops_chain_observation
```

## 完了の条件の確かめ（4/4）

private spec 側の記録に従う（ポインタのみ）。`docs/spec` の TASK-998。この節（4/4）は #14738。

時点のコミットは `c83b924b1727dd15c80d8505ed74f671b5086077`（3/4 の squash のコミット）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `#[test]`・`cfg!(`・`#[ignore` の行数。下のコードブロック (1) | `5`・`2`・`0` |
| (2) | 試験の名前 | 5 本の `fn` の所在と試験のファイルの所在。下のコードブロック (2) | `99`・`111`・`146`・`172`・`233` 行目と `crates/contract/tests/cpu_ops_chain_observation.rs` |
| (3) | 値の表と試験の固定した値 | 試験と頁から値の行を引く。下のコードブロック (3) | 試験は 124・152・240・247・250・253・259 行目、頁は 34・42・43・62・68・69 行目 |
| (4) | CI（ubuntu） | push の run のログ。下のコードブロック (4) | `success`・`5 passed; 0 failed; 0 ignored`（段 `make verify` と段 `make build-profiles`） |
| (5) | CI（macOS arm64） | push の run のログ。下のコードブロック (5) | `5 passed; 0 failed; 0 ignored`（段 `make verify` と段 `make build-profiles`） |
| (6) | wasm32 の lint | push の run のログ。下のコードブロック (6) | `simd128`・`scalar` の 2 行 |
| (7) | ジョブの環境 | `Set up job` の段。下のコードブロック (7) | `runs-on: ubuntu-latest` は `Image: ubuntu-26.04`、`runs-on: macos-latest` は `Image: macos-26-arm64`、`runs-on: ubuntu-24.04-arm` は `Image: ubuntu-24.04-arm` |
| (8) | 依存の差と `[[test]]` の 1 節 | `git diff` と `make deps-check` の段。下のコードブロック (8) | 差は空・`[[test]]` の 4 行・`[deps-check.sh] ok` の 1 行 |
| (9) | `crates` の差と `unsafe` の語の数 | 3 本の squash それぞれの `git diff`。下のコードブロック (9) | 差は空が 3 回・`0` が 3 回 |

(1)

```console
$ git show "c83b924b1727dd15c80d8505ed74f671b5086077":crates/contract/tests/cpu_ops_chain_observation.rs | grep -c '^[[:space:]]*#\[test\]'
5
$ git show "c83b924b1727dd15c80d8505ed74f671b5086077":crates/contract/tests/cpu_ops_chain_observation.rs | grep -c 'cfg!('
2
$ git show "c83b924b1727dd15c80d8505ed74f671b5086077":crates/contract/tests/cpu_ops_chain_observation.rs | grep -c '#\[ignore'
0
```

(2)

```console
$ git grep -n "fn chain_input_has_the_recorded_shape" "c83b924b1727dd15c80d8505ed74f671b5086077" -- crates
c83b924b1727dd15c80d8505ed74f671b5086077:crates/contract/tests/cpu_ops_chain_observation.rs:99:fn chain_input_has_the_recorded_shape() {
$ git grep -n "fn four_lane_scores_differ_from_scalar_scores_by_rounding" "c83b924b1727dd15c80d8505ed74f671b5086077" -- crates
c83b924b1727dd15c80d8505ed74f671b5086077:crates/contract/tests/cpu_ops_chain_observation.rs:111:fn four_lane_scores_differ_from_scalar_scores_by_rounding() {
$ git grep -n "fn chain_three_indices_at_k64" "c83b924b1727dd15c80d8505ed74f671b5086077" -- crates
c83b924b1727dd15c80d8505ed74f671b5086077:crates/contract/tests/cpu_ops_chain_observation.rs:146:fn chain_three_indices_at_k64() {
$ git grep -n "fn three_indices_detect_a_swap_and_a_replacement" "c83b924b1727dd15c80d8505ed74f671b5086077" -- crates
c83b924b1727dd15c80d8505ed74f671b5086077:crates/contract/tests/cpu_ops_chain_observation.rs:172:fn three_indices_detect_a_swap_and_a_replacement() {
$ git grep -n "fn boundary_gap_below_rounding_changes_the_top_set" "c83b924b1727dd15c80d8505ed74f671b5086077" -- crates
c83b924b1727dd15c80d8505ed74f671b5086077:crates/contract/tests/cpu_ops_chain_observation.rs:233:fn boundary_gap_below_rounding_changes_the_top_set() {
$ git ls-tree -r --name-only "c83b924b1727dd15c80d8505ed74f671b5086077" -- crates/contract/tests/cpu_ops_chain_observation.rs
crates/contract/tests/cpu_ops_chain_observation.rs
```

(3)

```console
$ git show "c83b924b1727dd15c80d8505ed74f671b5086077":crates/contract/tests/cpu_ops_chain_observation.rs | grep -nE '5\.722046e-6_f32|\(64, 0, 11\)|2177, 2286|\(2176, 2, 403\)|\[39\]|\[15994\]|9\.536743e-7_f32'
124:    assert_eq!(max_abs_diff(&scalar, &lanes), 5.722046e-6_f32);
152:    assert_eq!(three_indices(&top_scalar, &top_lanes), (64, 0, 11));
240:            2177, 2286, 3196, 3399, 3745, 7106, 12740, 13794, 14864, 16123, 18945
247:    assert_eq!(three_indices(&top_scalar, &top_lanes), (2176, 2, 403));
250:    assert_eq!(set_s.difference(&set_l).copied().collect::<Vec<_>>(), [39]);
253:        [15994]
259:    assert_eq!(gap, 9.536743e-7_f32);
$ git show "c83b924b1727dd15c80d8505ed74f671b5086077":docs/cpu-ops-chain-observation.md | grep -nE '5\.722046e-6|11/64|2177, 2286|2176, 2, 403|9\.536743e-7'
34:| `four_lane_scores_differ_from_scalar_scores_by_rounding` | 本体の `cfg!` が 2 つ。`all(target_arch = "wasm32", target_feature = "simd128")` では `gemm_simd` のビット一致の確かめを流さずに終える。`all(target_arch = "aarch64", target_feature = "neon")` が `gemm_simd` の期待を選ぶ | scalar と 4 レーンを `compare_f32(.., T1)` で比べると `compared()` が 20,000 で `is_match()`。ビットの違う要素がある。差の最大が `5.722046e-6`。`gemm_simd` は、neon が有効な aarch64 では 4 レーンの参照とビットまで一致し、それ以外（wasm32 の simd128 を除く）では `gemm_scalar` とビットまで一致する |
42:| 2 つのスコア列の差の最大 | `5.722046e-6` | `four_lane_scores_differ_from_scalar_scores_by_rounding` |
43:| k=64 の 3 指標 | 位置ごとのスロットの一致 64/64・上位集合の差 0 件・スコアのビット列の一致 11/64 | `chain_three_indices_at_k64` |
62:| `boundary_gap_below_rounding_changes_the_top_set` | なし | 集合が変わる `k` の列が 11 件。k=2177 で `three_indices` が `(2176, 2, 403)`、scalar の側だけにあるスロットが 39、4 レーンの側だけにあるスロットが 15994。k=2177 の境界の差が `9.536743e-7` で、`1.0e-6` より小さく、差の最大より小さい。k=64 では (ii) が 0 |
68:| 集合が変わる `k` | `2177, 2286, 3196, 3399, 3745, 7106, 12740, 13794, 14864, 16123, 18945`（11 件。64 を含まない） |
69:| k=2177 | 集合の差 2（scalar の側だけにスロット 39、4 レーンの側だけにスロット 15994）・位置ごとのスロットの一致 2176・スコアのビット列の一致 403・境界の差 `9.536743e-7` |

(4)

```console
$ gh run list --branch main --event push --commit c83b924b1727dd15c80d8505ed74f671b5086077 --workflow ci.yml --json databaseId --jq '.[].databaseId'
48377704725
$ gh run view 48377704725 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^(make verify|make deny|wasm32 build)"))|"\(.name): \(.conclusion)")'
success
c83b924b1727dd15c80d8505ed74f671b5086077
make deny (cargo-deny): success
wasm32 build + size + node (ubuntu-24.04-arm): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view 48377704725 --job 148578983946 --log | awk -F'\t' '$2=="make verify"' | grep -oE 'test (chain_input_has_the_recorded_shape|four_lane_scores_differ_from_scalar_scores_by_rounding|chain_three_indices_at_k64|three_indices_detect_a_swap_and_a_replacement|boundary_gap_below_rounding_changes_the_top_set) \.\.\. ok' | sort | uniq -c
      1 test boundary_gap_below_rounding_changes_the_top_set ... ok
      1 test chain_input_has_the_recorded_shape ... ok
      1 test chain_three_indices_at_k64 ... ok
      1 test four_lane_scores_differ_from_scalar_scores_by_rounding ... ok
      1 test three_indices_detect_a_swap_and_a_replacement ... ok
$ gh run view 48377704725 --job 148578983946 --log | awk -F'\t' '$2=="make verify"' | awk '/Running tests\/cpu_ops_chain_observation\.rs/{k=1} k&&/test result:/{print;exit}' | grep -oE 'test result: [^;]+; [0-9]+ failed; [0-9]+ ignored'
test result: ok. 5 passed; 0 failed; 0 ignored
$ gh run view 48377704725 --job 148578983946 --log | awk -F'\t' '$2=="make build-profiles (feature 組ごとの build / clippy / test + wasm32 check + wasm-abi の 2 版の release ビルド)"' | grep -oE 'test (chain_input_has_the_recorded_shape|four_lane_scores_differ_from_scalar_scores_by_rounding|chain_three_indices_at_k64|three_indices_detect_a_swap_and_a_replacement|boundary_gap_below_rounding_changes_the_top_set) \.\.\. ok' | sort | uniq -c
      1 test boundary_gap_below_rounding_changes_the_top_set ... ok
      1 test chain_input_has_the_recorded_shape ... ok
      1 test chain_three_indices_at_k64 ... ok
      1 test four_lane_scores_differ_from_scalar_scores_by_rounding ... ok
      1 test three_indices_detect_a_swap_and_a_replacement ... ok
$ gh run view 48377704725 --job 148578983946 --log | awk -F'\t' '$2=="make build-profiles (feature 組ごとの build / clippy / test + wasm32 check + wasm-abi の 2 版の release ビルド)"' | awk '/Running tests\/cpu_ops_chain_observation\.rs/{k=1} k&&/test result:/{print;exit}' | grep -oE 'test result: [^;]+; [0-9]+ failed; [0-9]+ ignored'
test result: ok. 5 passed; 0 failed; 0 ignored
```

(5)

```console
$ gh run view 48377704725 --job 148579393012 --log | awk -F'\t' '$2=="make verify"' | grep -oE 'test (chain_input_has_the_recorded_shape|four_lane_scores_differ_from_scalar_scores_by_rounding|chain_three_indices_at_k64|three_indices_detect_a_swap_and_a_replacement|boundary_gap_below_rounding_changes_the_top_set) \.\.\. ok' | sort | uniq -c
      1 test boundary_gap_below_rounding_changes_the_top_set ... ok
      1 test chain_input_has_the_recorded_shape ... ok
      1 test chain_three_indices_at_k64 ... ok
      1 test four_lane_scores_differ_from_scalar_scores_by_rounding ... ok
      1 test three_indices_detect_a_swap_and_a_replacement ... ok
$ gh run view 48377704725 --job 148579393012 --log | awk -F'\t' '$2=="make verify"' | awk '/Running tests\/cpu_ops_chain_observation\.rs/{k=1} k&&/test result:/{print;exit}' | grep -oE 'test result: [^;]+; [0-9]+ failed; [0-9]+ ignored'
test result: ok. 5 passed; 0 failed; 0 ignored
$ gh run view 48377704725 --job 148579393012 --log | awk -F'\t' '$2=="make build-profiles"' | grep -oE 'test (chain_input_has_the_recorded_shape|four_lane_scores_differ_from_scalar_scores_by_rounding|chain_three_indices_at_k64|three_indices_detect_a_swap_and_a_replacement|boundary_gap_below_rounding_changes_the_top_set) \.\.\. ok' | sort | uniq -c
      1 test boundary_gap_below_rounding_changes_the_top_set ... ok
      1 test chain_input_has_the_recorded_shape ... ok
      1 test chain_three_indices_at_k64 ... ok
      1 test four_lane_scores_differ_from_scalar_scores_by_rounding ... ok
      1 test three_indices_detect_a_swap_and_a_replacement ... ok
$ gh run view 48377704725 --job 148579393012 --log | awk -F'\t' '$2=="make build-profiles"' | awk '/Running tests\/cpu_ops_chain_observation\.rs/{k=1} k&&/test result:/{print;exit}' | grep -oE 'test result: [^;]+; [0-9]+ failed; [0-9]+ ignored'
test result: ok. 5 passed; 0 failed; 0 ignored
```

(6)

```console
$ gh run view 48377704725 --job 148578983815 --log | awk -F'\t' '$2=="make wasm-verify"' | grep -oE '\[wasm-verify\.sh\] cargo clippy \(crates/contract tests, wasm32-unknown-unknown, (simd128|scalar)\) -D warnings'
[wasm-verify.sh] cargo clippy (crates/contract tests, wasm32-unknown-unknown, simd128) -D warnings
[wasm-verify.sh] cargo clippy (crates/contract tests, wasm32-unknown-unknown, scalar) -D warnings
```

(7)

```console
$ gh run view 48377704725 --job 148578983946 --log | awk -F'\t' '$2=="Set up job"' | grep -oE 'Image: [a-z0-9.-]+'
Image: ubuntu-26.04
$ gh run view 48377704725 --job 148579393012 --log | awk -F'\t' '$2=="Set up job"' | grep -oE 'Image: [a-z0-9.-]+'
Image: macos-26-arm64
$ gh run view 48377704725 --job 148578983815 --log | awk -F'\t' '$2=="Set up job"' | grep -oE 'Image: [a-z0-9.-]+'
Image: ubuntu-24.04-arm
```

(8)

```console
$ git diff --stat "4bc16b51c25ec18d6669c2d54f3d1cb0fcf1d193^" "4bc16b51c25ec18d6669c2d54f3d1cb0fcf1d193" -- Cargo.lock deps-approved.toml
$ git diff -U0 "4bc16b51c25ec18d6669c2d54f3d1cb0fcf1d193^" "4bc16b51c25ec18d6669c2d54f3d1cb0fcf1d193" -- crates/contract/Cargo.toml | grep '^[-+]' | grep -v -e '^+++ ' -e '^--- '
+[[test]]
+name = "cpu_ops_chain_observation"
+required-features = ["cpu-ops", "test-support"]
+
$ gh run view 48377704725 --job 148578983102 --log | awk -F'\t' '$2=="make deps-check"' | grep -oE '\[deps-check\.sh\] ok: .*'
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
```

(9)

```console
$ git diff --stat "4bc16b51c25ec18d6669c2d54f3d1cb0fcf1d193^" "4bc16b51c25ec18d6669c2d54f3d1cb0fcf1d193" -- crates/contract/src crates/core
$ git diff --stat "6299c6396c8e9fed511d31c8750b48edfa78ed72^" "6299c6396c8e9fed511d31c8750b48edfa78ed72" -- crates/contract/src crates/core
$ git diff --stat "c83b924b1727dd15c80d8505ed74f671b5086077^" "c83b924b1727dd15c80d8505ed74f671b5086077" -- crates/contract/src crates/core
$ git diff -U0 "4bc16b51c25ec18d6669c2d54f3d1cb0fcf1d193^" "4bc16b51c25ec18d6669c2d54f3d1cb0fcf1d193" -- crates | grep '^+' | grep -v '^+++ ' | grep -c unsafe
0
$ git diff -U0 "6299c6396c8e9fed511d31c8750b48edfa78ed72^" "6299c6396c8e9fed511d31c8750b48edfa78ed72" -- crates | grep '^+' | grep -v '^+++ ' | grep -c unsafe
0
$ git diff -U0 "c83b924b1727dd15c80d8505ed74f671b5086077^" "c83b924b1727dd15c80d8505ed74f671b5086077" -- crates | grep '^+' | grep -v '^+++ ' | grep -c unsafe
0
```

## 結果がスコア列だけで決まることの試験（TASK-2454 の 1/4）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2454。親 Issue は #2346。

この節の試験は #19772（PR #21995）。

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 試験のファイル | `crates/contract/tests/cpu_ops_chain_score_only.rs`（`Cargo.toml` の `[[test]]` に `required-features = ["cpu-ops", "test-support"]`） |
| 共有の module | `crates/contract/tests/chain_support/mod.rs`。`chain_input`・`four_lane_scores`・`scalar_scores`・`simd_scores`・`to_entries`・`start` と定数 `N`（20,000）・`DIM`（128）を持つ。`cpu_ops_chain_observation.rs` と共有する |
| 呼ぶ口 | `CpuOps::gemm_scalar`・`CpuOps::gemm_simd`・`CpuOps::topk_partial_scalar`・`CpuOps::topk_partial_simd`。型は `DefaultCpuOps` |
| 入力 | 同じ頁の 1/4 の節（TASK-998）の「入力」と同じ列（`chain_support::chain_input`） |
| 比べ | `reference_topk_f32`・`compare_topk` |
| 関連の頁 | `docs/cpu-ops-topk-order.md`（TASK-2450）・`docs/cpu-ops-gemm-neon-rules.md`（TASK-2446） |

### 補助の関数

- `KS`: k の列 `[1, 64, 1000]`。
- `Pick`（`Scalar`・`Simd`）と `top_k_with`: 選んだ方の `topk_partial_*` を呼び、戻りが `Ok` であることを確かめて出力を返す。出力は `(7, 7.0)` で埋めた長さ k の列から始める。
- `bits_of`: スロットとスコアの `to_bits()` の組の列を返す。

### 試験

| 試験 | cfg | 期待 |
| ---- | --- | ---- |
| `chain_result_is_a_function_of_the_score_bits` | なし | scalar のスコア列と 4 レーンのスコア列のそれぞれで、k が 1・64・1000 のとき、`topk_partial_scalar` と `topk_partial_simd` の結果がスロットとスコアのビットまで同じ。どちらも `reference_topk_f32` と `compare_topk` で一致する |
| `scores_with_identical_bits_from_different_routes_give_identical_results` | 本体の `cfg!` が 2 つ。`all(target_arch = "wasm32", target_feature = "simd128")` では最初に戻る。`all(target_arch = "aarch64", target_feature = "neon")` が期待を選ぶ | neon が有効な aarch64 では 4 レーンの参照、それ以外では `scalar_scores` を期待に選び、`simd_scores` が 20,000 件すべてでビットまで一致する。k が 1・64・1000 のとき、`simd_scores` と期待の 2 つの列に `topk_partial_scalar` をかけた結果がスロットとスコアのビットまで同じ |

## 丸め差が境界の差を上回る小さな入力の試験（TASK-2454 の 2/4）

この節の試験は #19773（PR #21999）。

### 補助の関数

- `small_input`: 3 行 8 次元（`SMALL_ROWS = 3`・`SMALL_DIM = 8`）の行列と、すべて 1.0 の列を返す。
- `small_scalar_scores`・`small_simd_scores`: それぞれ `gemm_scalar`・`gemm_simd` で 3 件のスコア列を作る。
- `small_four_lane_scores`: 4 レーンに `mul_add` で積み、`(l0 + l1) + (l2 + l3)` で畳む。

### 試験

| 試験 | cfg | 期待 |
| ---- | --- | ---- |
| `rounding_above_the_boundary_gap_changes_the_top_set_at_a_fixed_k` | 本体の `cfg!` が 2 つ。`gemm_simd` の確かめは、wasm32 の simd128 では流さず、neon が有効な aarch64 では 4 レーン、それ以外では scalar とのビット一致を期待に選ぶ | 下の値の表。k=1・2 で、scalar 版と simd 版の Top-k の結果がスロットとスコアのビットまで同じで、どちらも `reference_topk_f32` と `compare_topk` で一致する |

### 値

| 値 | 中身 |
| -- | ---- |
| 入力の行 0・1・2（`b` は全部 1.0） | `[16777216.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0]`・`[16777218.0, 0.0, …]`・`[33554432.0, 0.0, …]` |
| `gemm_scalar` の 3 件 | `[16777216.0, 16777218.0, 33554432.0]`（ビット比べ） |
| 4 レーンの 3 件 | `[16777218.0, 16777218.0, 33554432.0]`（ビット比べ） |
| ビットが違う行 | 0 だけ |
| k=1 のスロット | scalar の列・4 レーンの列とも `[2]` |
| k=2 のスロット | scalar の列 `[2, 1]`・4 レーンの列 `[2, 0]`。スロットの集合の対称差の件数は 2 |
| 境界の差 | scalar の列の 2 番目と 3 番目のスコアの差が `2.0`。2 つの列の差の最大も `2.0`。境界の差は差の最大以下 |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features test-support --test cpu_ops_chain_score_only
```

## 完了の条件の確かめ（TASK-2454 の 4/4）

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2454。この節（4/4）は #19775。

時点のコミットは `0d70f3108b747ae8429626340f129ee13f7a62b6`（2/4 の squash のコミット）。CI は、時点のコミットを祖先に持つ main の push の run `48422874499`（headSha `af5ecaf1c4156df2e1bd65d17d9fdc0727b45201`）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `#[test]`・`cfg!(`・`#[ignore` の行数。下のコードブロック (1) | `3`・`4`・`0` |
| (2) | 試験の名前 | 3 本の `fn` の所在と試験のファイルの所在。下のコードブロック (2) | `39`・`63`・`142` 行目と `crates/contract/tests/cpu_ops_chain_score_only.rs` |
| (3) | 値の表と試験の固定した値 | 試験（時点のコミット）と頁（3/4 の squash `26be357a8983187f25e07df3d65112d38a32e269`）から値の行を引く。下のコードブロック (3) | 試験は 11・96・97・98・149・153・175・176・196・197 行目、頁は 266・267・289・290・291・294・295 行目 |
| (4) | CI（ubuntu） | push の run のログ。下のコードブロック (4) | `success`・`3 passed; 0 failed; 0 ignored`（段 `make verify` と段 `make build-profiles`） |
| (5) | CI（macOS arm64） | push の run のログ。下のコードブロック (5) | `3 passed; 0 failed; 0 ignored`（段 `make verify` と段 `make build-profiles`） |
| (6) | wasm32 の lint | push の run のログ。下のコードブロック (6) | `simd128`・`scalar` の 2 行 |
| (7) | ジョブの環境 | `Set up job` の段。下のコードブロック (7) | `runs-on: ubuntu-latest` は `Image: ubuntu-26.04`、`runs-on: macos-latest` は `Image: macos-26-arm64`、`runs-on: ubuntu-24.04-arm` は `Image: ubuntu-24.04-arm` |
| (8) | 依存の差と `[[test]]` の 1 節 | 1/4 の squash の差分と `make deps-check` の段。下のコードブロック (8) | 差は空・`[[test]]` の 4 行・`[deps-check.sh] ok` の 1 行 |
| (9) | `crates` の差と `unsafe` の語の数 | 1/4・2/4・3/4 の squash それぞれの差分。下のコードブロック (9) | 差は空が 3 回・`0` が 3 回 |

(1)

```console
$ git show "0d70f3108b747ae8429626340f129ee13f7a62b6":crates/contract/tests/cpu_ops_chain_score_only.rs | grep -c '^[[:space:]]*#\[test\]'
3
$ git show "0d70f3108b747ae8429626340f129ee13f7a62b6":crates/contract/tests/cpu_ops_chain_score_only.rs | grep -c 'cfg!('
4
$ git show "0d70f3108b747ae8429626340f129ee13f7a62b6":crates/contract/tests/cpu_ops_chain_score_only.rs | grep -c '#\[ignore'
0
```

(2)

```console
$ git grep -n "fn chain_result_is_a_function_of_the_score_bits" "0d70f3108b747ae8429626340f129ee13f7a62b6" -- crates
0d70f3108b747ae8429626340f129ee13f7a62b6:crates/contract/tests/cpu_ops_chain_score_only.rs:39:fn chain_result_is_a_function_of_the_score_bits() {
$ git grep -n "fn scores_with_identical_bits_from_different_routes_give_identical_results" "0d70f3108b747ae8429626340f129ee13f7a62b6" -- crates
0d70f3108b747ae8429626340f129ee13f7a62b6:crates/contract/tests/cpu_ops_chain_score_only.rs:63:fn scores_with_identical_bits_from_different_routes_give_identical_results() {
$ git grep -n "fn rounding_above_the_boundary_gap_changes_the_top_set_at_a_fixed_k" "0d70f3108b747ae8429626340f129ee13f7a62b6" -- crates
0d70f3108b747ae8429626340f129ee13f7a62b6:crates/contract/tests/cpu_ops_chain_score_only.rs:142:fn rounding_above_the_boundary_gap_changes_the_top_set_at_a_fixed_k() {
$ git ls-tree -r --name-only "0d70f3108b747ae8429626340f129ee13f7a62b6" -- crates/contract/tests/cpu_ops_chain_score_only.rs
crates/contract/tests/cpu_ops_chain_score_only.rs
```

(3)

```console
$ git show "0d70f3108b747ae8429626340f129ee13f7a62b6":crates/contract/tests/cpu_ops_chain_score_only.rs | grep -nE '16_777_216\.0|16_777_218\.0|33_554_432\.0|\[2, 1\]|\[2, 0\]|2\.0_f32|\[1, 64, 1000\]'
11:const KS: [usize; 3] = [1, 64, 1000];
96:    a[..4].copy_from_slice(&[16_777_216.0, 1.0, 1.0, 1.0]);
97:    a[SMALL_DIM] = 16_777_218.0;
98:    a[2 * SMALL_DIM] = 33_554_432.0;
149:        bits(&[16_777_216.0, 16_777_218.0, 33_554_432.0])
153:        bits(&[16_777_218.0, 16_777_218.0, 33_554_432.0])
175:    assert_eq!(slots(&by_scalar), [2, 1]);
176:    assert_eq!(slots(&by_lanes), [2, 0]);
196:    assert_eq!(gap.to_bits(), 2.0_f32.to_bits());
197:    assert_eq!(max_diff.to_bits(), 2.0_f32.to_bits());
$ git show "26be357a8983187f25e07df3d65112d38a32e269":docs/cpu-ops-chain-observation.md | grep -nE '16777216\.0|16777218\.0|33554432\.0|\[2, 1\]|\[2, 0\]|`2\.0`|1・64・1000'
266:| `chain_result_is_a_function_of_the_score_bits` | なし | scalar のスコア列と 4 レーンのスコア列のそれぞれで、k が 1・64・1000 のとき、`topk_partial_scalar` と `topk_partial_simd` の結果がスロットとスコアのビットまで同じ。どちらも `reference_topk_f32` と `compare_topk` で一致する |
267:| `scores_with_identical_bits_from_different_routes_give_identical_results` | 本体の `cfg!` が 2 つ。`all(target_arch = "wasm32", target_feature = "simd128")` では最初に戻る。`all(target_arch = "aarch64", target_feature = "neon")` が期待を選ぶ | neon が有効な aarch64 では 4 レーンの参照、それ以外では `scalar_scores` を期待に選び、`simd_scores` が 20,000 件すべてでビットまで一致する。k が 1・64・1000 のとき、`simd_scores` と期待の 2 つの列に `topk_partial_scalar` をかけた結果がスロットとスコアのビットまで同じ |
289:| 入力の行 0・1・2（`b` は全部 1.0） | `[16777216.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0]`・`[16777218.0, 0.0, …]`・`[33554432.0, 0.0, …]` |
290:| `gemm_scalar` の 3 件 | `[16777216.0, 16777218.0, 33554432.0]`（ビット比べ） |
291:| 4 レーンの 3 件 | `[16777218.0, 16777218.0, 33554432.0]`（ビット比べ） |
294:| k=2 のスロット | scalar の列 `[2, 1]`・4 レーンの列 `[2, 0]`。スロットの集合の対称差の件数は 2 |
295:| 境界の差 | scalar の列の 2 番目と 3 番目のスコアの差が `2.0`。2 つの列の差の最大も `2.0`。境界の差は差の最大以下 |
```

(4)

```console
$ gh run list --branch main --event push --commit 0d70f3108b747ae8429626340f129ee13f7a62b6 --workflow ci.yml --json databaseId,conclusion --jq '.[]|"\(.databaseId) \(.conclusion)"'
48422660559 cancelled
$ git merge-base --is-ancestor "0d70f3108b747ae8429626340f129ee13f7a62b6" af5ecaf1c4156df2e1bd65d17d9fdc0727b45201 && echo 0
0
$ gh run view 48422874499 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^(make verify|make deny|wasm32 build)"))|"\(.name): \(.conclusion)")'
success
af5ecaf1c4156df2e1bd65d17d9fdc0727b45201
wasm32 build + size + node (ubuntu-24.04-arm): success
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
make verify + build-profiles (macos-latest): success
$ gh run view 48422874499 --job 148732759584 --log | awk -F'\t' '$2=="make verify"' | grep -oE 'test (chain_result_is_a_function_of_the_score_bits|scores_with_identical_bits_from_different_routes_give_identical_results|rounding_above_the_boundary_gap_changes_the_top_set_at_a_fixed_k) \.\.\. ok' | sort | uniq -c
      1 test chain_result_is_a_function_of_the_score_bits ... ok
      1 test rounding_above_the_boundary_gap_changes_the_top_set_at_a_fixed_k ... ok
      1 test scores_with_identical_bits_from_different_routes_give_identical_results ... ok
$ gh run view 48422874499 --job 148732759584 --log | awk -F'\t' '$2=="make verify"' | awk '/Running tests\/cpu_ops_chain_score_only\.rs/{k=1} k&&/test result:/{print;exit}' | grep -oE 'test result: [^;]+; [0-9]+ failed; [0-9]+ ignored'
test result: ok. 3 passed; 0 failed; 0 ignored
$ gh run view 48422874499 --job 148732759584 --log | awk -F'\t' '$2=="make build-profiles (feature 組ごとの build / clippy / test + wasm32 check + wasm-abi の 2 版の release ビルド)"' | grep -oE 'test (chain_result_is_a_function_of_the_score_bits|scores_with_identical_bits_from_different_routes_give_identical_results|rounding_above_the_boundary_gap_changes_the_top_set_at_a_fixed_k) \.\.\. ok' | sort | uniq -c
      1 test chain_result_is_a_function_of_the_score_bits ... ok
      1 test rounding_above_the_boundary_gap_changes_the_top_set_at_a_fixed_k ... ok
      1 test scores_with_identical_bits_from_different_routes_give_identical_results ... ok
$ gh run view 48422874499 --job 148732759584 --log | awk -F'\t' '$2=="make build-profiles (feature 組ごとの build / clippy / test + wasm32 check + wasm-abi の 2 版の release ビルド)"' | awk '/Running tests\/cpu_ops_chain_score_only\.rs/{k=1} k&&/test result:/{print;exit}' | grep -oE 'test result: [^;]+; [0-9]+ failed; [0-9]+ ignored'
test result: ok. 3 passed; 0 failed; 0 ignored
```

(5)

```console
$ gh run view 48422874499 --job 148733032237 --log | awk -F'\t' '$2=="make verify"' | grep -oE 'test (chain_result_is_a_function_of_the_score_bits|scores_with_identical_bits_from_different_routes_give_identical_results|rounding_above_the_boundary_gap_changes_the_top_set_at_a_fixed_k) \.\.\. ok' | sort | uniq -c
      1 test chain_result_is_a_function_of_the_score_bits ... ok
      1 test rounding_above_the_boundary_gap_changes_the_top_set_at_a_fixed_k ... ok
      1 test scores_with_identical_bits_from_different_routes_give_identical_results ... ok
$ gh run view 48422874499 --job 148733032237 --log | awk -F'\t' '$2=="make verify"' | awk '/Running tests\/cpu_ops_chain_score_only\.rs/{k=1} k&&/test result:/{print;exit}' | grep -oE 'test result: [^;]+; [0-9]+ failed; [0-9]+ ignored'
test result: ok. 3 passed; 0 failed; 0 ignored
$ gh run view 48422874499 --job 148733032237 --log | awk -F'\t' '$2=="make build-profiles"' | grep -oE 'test (chain_result_is_a_function_of_the_score_bits|scores_with_identical_bits_from_different_routes_give_identical_results|rounding_above_the_boundary_gap_changes_the_top_set_at_a_fixed_k) \.\.\. ok' | sort | uniq -c
      1 test chain_result_is_a_function_of_the_score_bits ... ok
      1 test rounding_above_the_boundary_gap_changes_the_top_set_at_a_fixed_k ... ok
      1 test scores_with_identical_bits_from_different_routes_give_identical_results ... ok
$ gh run view 48422874499 --job 148733032237 --log | awk -F'\t' '$2=="make build-profiles"' | awk '/Running tests\/cpu_ops_chain_score_only\.rs/{k=1} k&&/test result:/{print;exit}' | grep -oE 'test result: [^;]+; [0-9]+ failed; [0-9]+ ignored'
test result: ok. 3 passed; 0 failed; 0 ignored
```

(6)

```console
$ gh run view 48422874499 --job 148732759476 --log | awk -F'\t' '$2=="make wasm-verify"' | grep -oE '\[wasm-verify\.sh\] cargo clippy \(crates/contract tests, wasm32-unknown-unknown, (simd128|scalar)\) -D warnings'
[wasm-verify.sh] cargo clippy (crates/contract tests, wasm32-unknown-unknown, simd128) -D warnings
[wasm-verify.sh] cargo clippy (crates/contract tests, wasm32-unknown-unknown, scalar) -D warnings
```

(7)

```console
$ gh run view 48422874499 --job 148732759584 --log | awk -F'\t' '$2=="Set up job"' | grep -oE 'Image: [a-z0-9.-]+'
Image: ubuntu-26.04
$ gh run view 48422874499 --job 148733032237 --log | awk -F'\t' '$2=="Set up job"' | grep -oE 'Image: [a-z0-9.-]+'
Image: macos-26-arm64
$ gh run view 48422874499 --job 148732759476 --log | awk -F'\t' '$2=="Set up job"' | grep -oE 'Image: [a-z0-9.-]+'
Image: ubuntu-24.04-arm
```

(8)

```console
$ git diff --stat "8b8a66096bf6373328952f9493017adef9188a9e^" "8b8a66096bf6373328952f9493017adef9188a9e" -- Cargo.lock deps-approved.toml
$ git diff -U0 "8b8a66096bf6373328952f9493017adef9188a9e^" "8b8a66096bf6373328952f9493017adef9188a9e" -- crates/contract/Cargo.toml | grep '^[-+]' | grep -v -e '^+++ ' -e '^--- '
+[[test]]
+name = "cpu_ops_chain_score_only"
+required-features = ["cpu-ops", "test-support"]
+
$ gh run view 48422874499 --job 148732759626 --log | awk -F'\t' '$2=="make deps-check"' | grep -oE '\[deps-check\.sh\] ok: .*'
[deps-check.sh] ok: all dependency requirements are pinned to =x.y.z and match deps-approved.toml
```

(9)

```console
$ git diff --stat "8b8a66096bf6373328952f9493017adef9188a9e^" "8b8a66096bf6373328952f9493017adef9188a9e" -- crates/contract/src crates/core
$ git diff --stat "0d70f3108b747ae8429626340f129ee13f7a62b6^" "0d70f3108b747ae8429626340f129ee13f7a62b6" -- crates/contract/src crates/core
$ git diff --stat "26be357a8983187f25e07df3d65112d38a32e269^" "26be357a8983187f25e07df3d65112d38a32e269" -- crates/contract/src crates/core
$ git diff -U0 "8b8a66096bf6373328952f9493017adef9188a9e^" "8b8a66096bf6373328952f9493017adef9188a9e" -- crates | grep '^+' | grep -v '^+++ ' | grep -c unsafe
0
$ git diff -U0 "0d70f3108b747ae8429626340f129ee13f7a62b6^" "0d70f3108b747ae8429626340f129ee13f7a62b6" -- crates | grep '^+' | grep -v '^+++ ' | grep -c unsafe
0
$ git diff -U0 "26be357a8983187f25e07df3d65112d38a32e269^" "26be357a8983187f25e07df3d65112d38a32e269" -- crates | grep '^+' | grep -v '^+++ ' | grep -c unsafe
0
```
