# `default` feature とテスト・診断専用 feature の検査（TASK-226）の所在と現状の事実

本リポのコードと公開テストから観測できる事実だけを記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-226。ポインタのみ）。本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 現状と前提の確認（1/3）（TASK-226）

1/3（#7355）で、コードと公開テストから観測できる事実だけを記録した。前提・完了の条件の正は private spec 側の記録に従う（ポインタのみ）。コードは変えていない。

### 前提

| 前提 | 本リポの物 | 確かめ方 |
| ---- | ---------- | -------- |
| TASK-5 | `crates/contract/Cargo.toml` の `[features]`・`crates/contract/src/lib.rs` の `cfg`・`scripts/build-profiles.sh` | `gh issue view 30 --json state`（CLOSED） |
| TASK-18 | CI の分け方（[ci-job-split](ci-job-split.md)） | `gh issue view 72 --json state`（CLOSED） |
| TASK-112 | 機材の要らないジョブの枠（[ci-device-free-jobs](ci-device-free-jobs.md)） | `gh issue view 393 --json state`（CLOSED） |

### 現状

feature の一覧は `[features]` を正とし、本書に全部を列挙し直さない。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `default` | `contract-core`・`cpu-isa`・`cpu-ops` の 3 つ | `sed -n '/\[features\]/,/^$/p' crates/contract/Cargo.toml` |
| 既定で無効の feature | `backend-*`・`graphics`・`ext-interop`・`native-blocking-wait` は `default` に入っていない。`backend-*` は `contract-core` を要する | 同上 |
| テスト・診断専用の feature | `test-support`（core の同名 feature へ転送）・`fault-injection`（含意なし）・`artifact-inspection`（`backend-metal` を要する）。`Cargo.toml` のコメントに「テスト・診断専用（本番ビルドに含めない）」とある | 同上 |
| 既存の試験 | `crates/contract/tests/feature_gate_scope.rs` は外部 crate を使わず `Cargo.toml` の文字列を読む。対象は `native-blocking-wait` と `ext-interop` の 2 つで、確かめるのは宣言・`default` に入らないこと・他の feature の含意にならないこと。`default` の中身の完全一致と、テスト・診断専用の 3 つは確かめていない | `cargo test -p fandhe-silicon-contract --test feature_gate_scope`（終了コード 0） |
| 組ごとの build / clippy / test | `scripts/build-profiles.sh` の `NATIVE_SETS` が、本番の組の 4 組・`artifact-inspection` 単独などで流す | `grep -n 'NATIVE_SETS' -A16 scripts/build-profiles.sh` |
| 依存グラフの組 | `scripts/profile-dep-graph-check.sh` の `PROFILES` は `cpu-only` と `compute-only-metal` の 2 つ | `grep -n '"cpu-only"\|"compute-only-metal"' scripts/profile-dep-graph-check.sh` |
| 公開 API の本番の組 | `scripts/public-api-check.sh` の `CONTRACT_PRODUCTION` は 9 件で、`backend-dx12-compute` とテスト・診断専用の feature は入っていない（[public-api-contract-check](public-api-contract-check.md)） | `grep -n 'CONTRACT_PRODUCTION' -A3 scripts/public-api-check.sh` |
| CI | `verify` ジョブが `make verify` と `make build-profiles` を、`deny` ジョブが `make deny` を呼ぶ | `grep -n 'make build-profiles\|make deny\|make verify' .github/workflows/ci.yml` |

### 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | 現状と前提の確認 | #7355 |
| 2/3 | 実装 | #7356 |
| 3/3 | CI への組み込み | #7357 |

親は #1148。後の段で足す試験の振る舞いは、その PR のコードと公開テストが示し、その PR で本書に節を足す。守る規約は [coding-rust](../.claude/rules/coding-rust.md)・[spec-confidentiality](../.claude/rules/spec-confidentiality.md)。

確かめた base は `0568b89d3c5ddc48973ea0133aba7f0447867bf3`、`docs/spec` の gitlink は `f603cba40283866ca89338a66a85a9bde085a0d9`。

## 実装（2/3）（TASK-226）

2/3（#7356）で、契約の crate の features を読む試験を足した。CI への組み込みの確かめは 3/3（#7357）。

### 所在と読み方

| 項目 | 内容 |
| ---- | ---- |
| 試験 | `crates/contract/tests/feature_default_scope.rs` |
| 読み方 | `cargo metadata --format-version 1 --no-deps` を `env!("CARGO")` で起動し、`fandhe-silicon-contract` の `features` を試験の中の小さな JSON 読み取りで取り出す（外部 crate なし）。該当 package が 0 件・2 件以上、形の違いは panic で止める |
| feature の組 | `cargo metadata` は有効な feature に左右されないので、どの組で流しても結果は同じ |
| 既存の試験との分担 | `feature_gate_scope.rs`（TASK-233）は `native-blocking-wait`・`ext-interop` の範囲として残す |

### 判定

| 判定 | 内容 |
| ---- | ---- |
| `default` | `contract-core`・`cpu-isa`・`cpu-ops` の 3 つと集合・件数が一致する |
| 既定で無効 | `backend-metal`・`backend-vulkan`・`backend-cuda`・`graphics`・`ext-interop`・`native-blocking-wait` が宣言されていて、`default` の含意の閉包に入らない |
| テスト・診断専用 | `test-support`・`fault-injection`・`artifact-inspection` が宣言されていて、`default` と本番の 4 組の含意の閉包に入らない。`artifact-inspection` は `backend-metal` を要する |
| 本番の組の写し | 試験の中の 4 組は `scripts/build-profiles.sh` の `NATIVE_SETS` の注記つき 4 行と一致することを別の試験が確かめる |

他の crate への転送（`/` を含む項目）と `dep:` は辿らない。`backend-dx12-compute` は判定の対象に入れていない。

### 対応するテスト

| 試験 | 内容 |
| ---- | ---- |
| `real_manifest_has_no_violations` | 実物の features の違反が 0 件 |
| `production_sets_match_build_profiles_script` | 本番の組の写しとスクリプトの一致 |
| `json_reader_*`・`contract_features_*` | JSON 読み取りと package の取り出し（不正入力・0 件・重複・文字列でない項目） |
| `control_*` | 陽性対照。実物の features を 1 か所だけ変えると違反が出る（既定で無効な 6 つ・テスト・診断専用の 3 つを `default` に足す、含意で届く 3 経路、`artifact-inspection` を空にする、`default` の削除と縮小、宣言の削除） |

### 確かめ方

- `cargo test -p fandhe-silicon-contract --test feature_default_scope`（終了コード 0。15 件）
- 手元の陽性対照: `crates/contract/Cargo.toml` の `default` に `graphics` を足すと `real_manifest_has_no_violations` が失敗する（終了コード 101。`default` の不一致と `graphics is reachable from default`）。`fault-injection` を足しても同様に失敗する（`fault-injection is reachable from default`）。どちらも確かめたあと戻した
- 流れる場所: `make verify`（`--all-features`）と、`scripts/build-profiles.sh` の各組の `cargo test -p fandhe-silicon-contract`

確かめた base は `cc2b977`。

## CI への組み込み（3/3）（TASK-226）

3/3（#7357）で、2/3 の試験が CI で流れていることと、feature を 1 つ足すと落ちることを確かめて記録した。CI の設定・スクリプトは変えていない（専用のジョブ・step・make ターゲットは足していない）。完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-226）。

### CI での走り方

試験は `crates/contract/tests/` にあるので、既存の 2 つの step で自動で流れる。どちらも CI の `verify` ジョブ（`make verify (fmt + clippy + test)`）の step。

| step（make ターゲット） | 流れ方 | 回数 |
| ----------------------- | ------ | ---- |
| `make verify` | `cargo test --workspace --all-features` | 1 |
| `make build-profiles` | 既定の組・`NATIVE_SETS` の 14 組・`--all-features` の各組の `cargo test -p fandhe-silicon-contract` | 16 |

確かめ方: `scripts/verify.sh`、`grep -n 'NATIVE_SETS' -A16 scripts/build-profiles.sh`、`grep -n 'make verify\|make build-profiles' .github/workflows/ci.yml`。`cargo metadata` は有効な feature に左右されないので、どの組でも結果は同じ。

### 確かめた main の CI

| 項目 | 内容 |
| ---- | ---- |
| run | `ci.yml` の push の run `39435713207`（sha `e2e1e0c`、conclusion は success） |
| `make verify` の step | success。`Running tests/feature_default_scope.rs` が 1 回、`15 passed; 0 failed` |
| `make build-profiles` の step | success。`Running tests/feature_default_scope.rs` が 16 回、どの回も `real_manifest_has_no_violations ... ok`・`15 tests` |

ログの数え方は、`verify` ジョブのログから step ごとに `Running tests/feature_default_scope.rs` と `real_manifest_has_no_violations ... ok` を数えた（どちらも合計 17 回、`FAILED` は 0 回）。

### feature を 1 つ足すと落ちること

| 確かめ | 内容 |
| ------ | ---- |
| 常設の陽性対照 | `control_*` の試験が、実物の features を 1 か所だけ変えた入力で違反を出す。上の CI の毎回の実行に含まれる |
| 手元（`graphics` を `default` に足す） | `cargo test -p fandhe-silicon-contract --test feature_default_scope` が終了コード 101。`real_manifest_has_no_violations` が失敗し、`default` の不一致を出す。戻したあと 15 件が通る |
| 手元（`fault-injection` を `default` に足す） | 終了コード 101。14 passed・1 failed（`real_manifest_has_no_violations`）で、`fault-injection is reachable from default`。戻したあと作業ツリーの差分は 0 |

### 品質ゲート

`make check` を通した（結果は PR の CI を参照）。`make verify`・`make deny` は、コードと設定を変えないため本 PR では手元で流していない（未実施）。

確かめた base は `e2e1e0c`、`docs/spec` の gitlink は `f603cba`。

## 今の値の補い（base 25d8dc2）

上の表と文は記録時点の値で、書き換えていない。今の値は次のとおり。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 本リポの現状の「組ごとの build / clippy / test」の確かめ方と「CI での走り方」の確かめ方 | `grep -n 'NATIVE_SETS' -A16 scripts/build-profiles.sh` → 配列が 33〜51 行目、閉じ括弧が 52 行目なので、`-A20` が要る（`grep -n 'NATIVE_SETS' -A20 scripts/build-profiles.sh` の先頭の当たりは 32 行目で、52 行目の `)` まで出る） | `grep -n 'NATIVE_SETS' -A20 scripts/build-profiles.sh` |
| 「CI での走り方」の表の `make build-profiles` | `NATIVE_SETS` は 14 組、`cargo test -p fandhe-silicon-contract` の回数は 16 → `NATIVE_SETS` は 19 組、回数は 21（既定の組 1 回、`NATIVE_SETS` の 19 組、`--all-features` 1 回） | `sed -n 33,51p scripts/build-profiles.sh \| grep -c '^  "'`（19） |

## 今の値の補い（base eda0509）

記録時点の表と既存の節は書き換えない。以下は base `eda0509` で観測した今の値（実行環境は GPU なしの Linux）。TASK-492 の 1/8 で、core に feature `artifact-inspection` が加わった。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 本リポの現状の「テスト・診断専用の feature」の行と、確かめの「テスト・診断専用」の行 | `artifact-inspection`（`backend-metal` を要する）で、core への転送の記述は無い → `["backend-metal", "fandhe-silicon-core/artifact-inspection"]`（`crates/contract/Cargo.toml` の 54 行目）で、`backend-metal` の要求に加えて core の同名 feature（`crates/core/Cargo.toml` の 28 行目 `artifact-inspection = []`）へ転送する。`default` と本番の 4 組の含意の閉包に入らない点は変わらない | `sed -n '/\[features\]/,/^$/p' crates/contract/Cargo.toml`、`git grep -n 'artifact-inspection' -- crates/core/Cargo.toml crates/contract/Cargo.toml` |
| 同じ行の `fault-injection`（含意なし） | 含意なし → `["fandhe-silicon-core/fault-injection"]`（`crates/contract/Cargo.toml` の 53 行目）で core の同名 feature へ転送する | `git grep -n 'fault-injection =' -- crates/contract/Cargo.toml` |

## 今の値の補い（base 3cd4a0c）

記録時点の表と既存の節は書き換えない。以下は base `3cd4a0c` で観測した今の値（実行環境は GPU なしの Linux）。1/8 の親のコミットは `c2abac4`。直前の「今の値の補い（base eda0509）」の後に、契約の crate の `artifact-inspection` に値が 1 つ加わった（[metal-artifact-hooks](metal-artifact-hooks.md)、TASK-492）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 本リポの現状の「テスト・診断専用の feature」の行と、確かめの「テスト・診断専用」の行の `artifact-inspection` | `["backend-metal", "fandhe-silicon-core/artifact-inspection"]` → `["backend-metal", "fandhe-silicon-core/artifact-inspection", "objc2-metal?/MTLBinaryArchive"]`（`crates/contract/Cargo.toml` の 54 行目）。`backend-metal` の要求と core の同名 feature への転送に加えて、`objc2-metal` の feature `MTLBinaryArchive` を有効にする。`default` と本番の 4 組の含意の閉包に入らない点は変わらない | `git grep -n 'artifact-inspection =' -- crates/contract/Cargo.toml` |
| `crates/core` の `artifact-inspection` | `crates/core/Cargo.toml` の 28 行目 `artifact-inspection = []` と `[[test]]` の `device_artifact_hooks`（267 行目）がある（変わらない） | `git grep -n 'artifact-inspection' -- crates/core/Cargo.toml` |

## 今の値の補い（base 2847d3c）

記録時点の表と既存の節は書き換えない。以下は base `2847d3c` で観測した今の値（実行環境は GPU なしの Linux）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 「今の値の補い（base eda0509）」の base `eda0509` | PR のブランチ上のコミットで、main の履歴には無い → main の履歴で 1/8 に当たるコミットは `b19eb22`（#8249）。そのコミットの `crates/core/Cargo.toml` の 28 行目 `artifact-inspection = []` と `crates/contract/Cargo.toml` の 54 行目の `artifact-inspection` の値は、その節の表のとおり | `git merge-base --is-ancestor eda0509 origin/main; echo $?`（1 が返る）、`git log --oneline origin/main --grep '#8249'`、`git show b19eb22:crates/contract/Cargo.toml \| grep -n 'artifact-inspection ='` |

## 今の値の補い（base cf11629）

記録時点の表と既存の節は書き換えない。以下は base `cf11629` で観測した今の値（実行環境は GPU なしの Linux）。TASK-1380 の 2/2 で、契約の crate にテスト・診断専用の feature `pvrtc-probe` が加わった（[metal-pvrtc-create-check](metal-pvrtc-create-check.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 本リポの現状の「テスト・診断専用の feature」の行と、確かめの「テスト・診断専用」の行（3 つとする記述） | `test-support`・`fault-injection`・`artifact-inspection` の 3 つ → 4 つ目として `pvrtc-probe` が加わる。`["backend-metal", "objc2-metal?/MTLPixelFormat", "objc2-metal?/MTLTexture"]`（`crates/contract/Cargo.toml`）で、`backend-metal` を要する。`default` と本番の組の含意の閉包に入らない点は変わらず、`crates/contract/tests/feature_default_scope.rs` が検査する | `git grep -n 'pvrtc-probe' -- crates/contract/Cargo.toml crates/contract/tests/feature_default_scope.rs` |

## 今の値の補い（`backend-metal,fault-injection` の組を足した後）

上の表と文は記録時点の値で、書き換えていない。`NATIVE_SETS` に `backend-metal,fault-injection` の組（`graphics` を付けない形の Metal の試験用）が加わった。今の値は次のとおり。

| 節 | 記録の値 → 今の値 | 測ったコマンド |
| -- | ----------------- | -------------- |
| 「組ごとの build / clippy / test」の確かめ方と「CI での走り方」の確かめ方の `grep -A` | 配列が 33〜51 行目で `-A20` → 配列が 34〜53 行目、閉じ括弧が 54 行目、`NATIVE_SETS=(` の行が 33 行目なので `-A21` が要る | `grep -n 'NATIVE_SETS' -A21 scripts/build-profiles.sh`（先頭の当たりは 33 行目で、54 行目の `)` まで出る） |
| 「CI での走り方」の表の `make build-profiles` | `NATIVE_SETS` は 19 組、`cargo test -p fandhe-silicon-contract` の回数は 21 → `NATIVE_SETS` は 20 組、回数は 22（既定の組 1 回、`NATIVE_SETS` の 20 組、`--all-features` 1 回） | `sed -n 34,53p scripts/build-profiles.sh \| grep -c '^  "'`（20） |

## 今の値の補い（`api-validation` を足した後）

記録時点の表と既存の節は書き換えない。契約の crate にテスト・診断専用の feature `api-validation` が加わった（[validation-layer](validation-layer.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| テスト・診断専用の feature の数 | 4 つ → 5 つ目として `api-validation = ["fandhe-silicon-core/api-validation"]`（`crates/contract/Cargo.toml`）が加わる。`default` と本番の組の含意の閉包に入らない点は変わらず、`feature_default_scope.rs` が検査する | `git grep -n 'api-validation' -- crates/contract/Cargo.toml crates/contract/tests/feature_default_scope.rs` |
| `NATIVE_SETS` の組の数と `cargo test -p fandhe-silicon-contract` の回数 | 23 組・25 回 → 24 組（`"api-validation"` の 1 行が加わる）・26 回（既定の組 1 回、`NATIVE_SETS` の 24 組、`--all-features` 1 回） | `awk '/^NATIVE_SETS=\(/{f=1;next} f&&/^\)/{exit} f&&/^  "/{c++} END{print c}' scripts/build-profiles.sh`（24） |

## 今の値の補い（`backend-gl` を足した後）

記録時点の表と既存の節は書き換えない。契約の crate に GL の背後実装の feature `backend-gl` が加わった（[gl-backend-skeleton](gl-backend-skeleton.md)）。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| 本リポの現状の「既定で無効の feature」の行 | `backend-*` などの並び → `backend-gl = ["contract-core"]`（`crates/contract/Cargo.toml`）が加わり、`feature_default_scope.rs` の `OFF_BY_DEFAULT` は 9 件。`default` の含意の閉包に入らない点は変わらず、同じ試験が検査する | `git grep -n 'backend-gl' -- crates/contract/Cargo.toml crates/contract/tests/feature_default_scope.rs`、`grep -n 'OFF_BY_DEFAULT: ' crates/contract/tests/feature_default_scope.rs` |
| `NATIVE_SETS` の組の数と `cargo test -p fandhe-silicon-contract` の回数 | 24 組・26 回 → 25 組（`"backend-gl"` の 1 行が加わる）・27 回（既定の組 1 回、`NATIVE_SETS` の 25 組、`--all-features` 1 回） | `awk '/^NATIVE_SETS=\(/{f=1;next} f&&/^\)/{exit} f&&/^  "/{c++} END{print c}' scripts/build-profiles.sh`（25） |

## 今の値の補い（`shader-validation` を足した後）

記録時点の表と既存の節は書き換えない。契約の crate にテスト・診断専用の feature `shader-validation` が加わった。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| テスト・診断専用の feature の数 | 5 つ → 6 つ目として `shader-validation = ["fandhe-silicon-core/shader-validation"]`（`crates/contract/Cargo.toml`）が加わる。`default` と本番の組の含意の閉包に入らない点は変わらず、`feature_default_scope.rs` が検査する | `git grep -n 'shader-validation' -- crates/contract/Cargo.toml crates/contract/tests/feature_default_scope.rs` |
| `NATIVE_SETS` の組の数と `cargo test -p fandhe-silicon-contract` の回数 | 25 組・27 回 → 26 組（`"shader-validation"` の 1 行が加わる）・28 回（既定の組 1 回、`NATIVE_SETS` の 26 組、`--all-features` 1 回） | `awk '/^NATIVE_SETS=\(/{f=1;next} f&&/^\)/{exit} f&&/^  "/{c++} END{print c}' scripts/build-profiles.sh`（26） |

## 今の値の補い（`shader-validation` が Metal の header の feature を有効にした後）

記録時点の表と既存の節は書き換えない。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| `shader-validation` の定義 | `["fandhe-silicon-core/shader-validation"]` → `"objc2-metal?/MTLPipeline"`・`"objc2-metal?/MTLFunctionLog"`が加わる。`backend-metal` を付けない組の依存は変わらない | `git grep -n '^shader-validation' -- crates/contract/Cargo.toml` |

## 今の値の補い（`hot-reload` を足した後）

記録時点の表と既存の節は書き換えない。契約の crate にテスト・診断専用の feature `hot-reload` が加わった。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| テスト・診断専用の feature の数 | 6 つ → 7 つ目として `hot-reload = ["fandhe-silicon-core/hot-reload"]`（`crates/contract/Cargo.toml`）が加わる。`default` と本番の組の含意の閉包に入らない点は変わらず、`feature_default_scope.rs` が検査する | `git grep -n 'hot-reload' -- crates/contract/Cargo.toml crates/contract/tests/feature_default_scope.rs` |
| `NATIVE_SETS` の組の数と `cargo test -p fandhe-silicon-contract` の回数 | 26 組・28 回 → 27 組（`"hot-reload"` の 1 行が加わる）・29 回（既定の組 1 回、`NATIVE_SETS` の 27 組、`--all-features` 1 回） | `awk '/^NATIVE_SETS=\(/{f=1;next} f&&/^\)/{exit} f&&/^  "/{c++} END{print c}' scripts/build-profiles.sh`（27） |

## 今の値の補い（`backend-metal,hot-reload` の組を足した後）

記録時点の表と既存の節は書き換えない。`NATIVE_SETS` の最後に `backend-metal,hot-reload` の組が加わった。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| `NATIVE_SETS` の組の数と `cargo test -p fandhe-silicon-contract` の回数 | 27 組・29 回 → 28 組（`"backend-metal,hot-reload"` の 1 行が加わる）・30 回（既定の組 1 回、`NATIVE_SETS` の 28 組、`--all-features` 1 回） | `awk '/^NATIVE_SETS=\(/{f=1;next} f&&/^\)/{exit} f&&/^  "/{c++} END{print c}' scripts/build-profiles.sh`（28） |

## 今の値の補い（`backend-vulkan,hot-reload` の組を足した後）

記録時点の表と既存の節は書き換えない。`NATIVE_SETS` の最後に `backend-vulkan,hot-reload` の組が加わった。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| `NATIVE_SETS` の組の数と `cargo test -p fandhe-silicon-contract` の回数 | 28 組・30 回 → 29 組（`"backend-vulkan,hot-reload"` の 1 行が加わる）・31 回（既定の組 1 回、`NATIVE_SETS` の 29 組、`--all-features` 1 回） | `awk '/^NATIVE_SETS=\(/{f=1;next} f&&/^\)/{exit} f&&/^  "/{c++} END{print c}' scripts/build-profiles.sh`（29） |

## 今の値の補い（`backend-cuda,hot-reload` の組を足した後）

記録時点の表と既存の節は書き換えない。`NATIVE_SETS` の最後に `backend-cuda,hot-reload` の組が加わった。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| `NATIVE_SETS` の組の数と `cargo test -p fandhe-silicon-contract` の回数 | 29 組・31 回 → 30 組（`"backend-cuda,hot-reload"` の 1 行が加わる）・32 回（既定の組 1 回、`NATIVE_SETS` の 30 組、`--all-features` 1 回） | `awk '/^NATIVE_SETS=\(/{f=1;next} f&&/^\)/{exit} f&&/^  "/{c++} END{print c}' scripts/build-profiles.sh`（30） |

## 今の値の補い（`backend-vulkan-portability` の組を足した後）

記録時点の表と既存の節は書き換えない。`NATIVE_SETS` の最後に `backend-vulkan-portability` の組が加わった。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| `NATIVE_SETS` の組の数と `cargo test -p fandhe-silicon-contract` の回数 | 30 組・32 回 → 31 組（`"backend-vulkan-portability"` の 1 行が加わる）・33 回（既定の組 1 回、`NATIVE_SETS` の 31 組、`--all-features` 1 回） | `awk '/^NATIVE_SETS=\(/{f=1;next} f&&/^\)/{exit} f&&/^  "/{c++} END{print c}' scripts/build-profiles.sh`（31） |

## 今の値の補い（`backend-vulkan-portability` の範囲の検査を足した後）

記録時点の表と既存の節は書き換えない。`feature_default_scope.rs` に `backend-vulkan-portability`（TASK-1514）の判定が加わった。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| `OFF_BY_DEFAULT` の件数 | 10 件 → 11 件（`backend-vulkan-portability` が加わる） | `grep -n 'OFF_BY_DEFAULT: ' crates/contract/tests/feature_default_scope.rs` |
| 判定 | 加わる判定は、中身が `["backend-vulkan"]` と完全に一致すること、`default` と本番の組の含意の閉包に入らないこと、足した組がテスト・診断専用に届かないこと。`build-profiles.sh` の `NATIVE_SETS` と `WASM_SETS` に組が 1 行ずつあることは別の試験が見る | `grep -n 'portability' crates/contract/tests/feature_default_scope.rs` |
| 試験の件数 | 23 件 → 30 件 | `cargo test -p fandhe-silicon-contract --test feature_default_scope` |

## 今の値の補い（`backend-dx12-compute` の組を足した後）

記録時点の表と既存の節は書き換えない。`NATIVE_SETS` の最後に `contract-core,cpu-isa,cpu-ops,backend-dx12-compute` の組が加わった。

| 表の行 | 前の値 → 今の値 | 測ったコマンド |
| ------ | --------------- | -------------- |
| `NATIVE_SETS` の組の数と `cargo test -p fandhe-silicon-contract` の回数 | 31 組・33 回 → 32 組（`"contract-core,cpu-isa,cpu-ops,backend-dx12-compute"` の 1 行が加わる）・34 回（既定の組 1 回、`NATIVE_SETS` の 32 組、`--all-features` 1 回） | `awk '/^NATIVE_SETS=\(/{f=1;next} f&&/^\)/{exit} f&&/^  "/{c++} END{print c}' scripts/build-profiles.sh`（32） |
