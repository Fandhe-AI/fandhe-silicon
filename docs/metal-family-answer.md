# Metal の背後実装の GPU family の問いの答えと能力の表の値（TASK-185）の所在と本リポの現状

TASK-185 の作業のうち、Metal の背後実装が Apple の GPU family を問う順と、`supportsFamily` の答えを `NO` に差し替えたときの能力の表の値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-185。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 問う順の関数 | `highest_apple_family`（macOS 以外でもビルドされる） | `grep -n 'fn highest_apple_family' crates/contract/src/backend_metal.rs` |
| 捕捉の関数 | `imp` module の `capture_capabilities`（差し込みなし）と `capture_with_no_above`（`supportsFamily` の答えを `highest_apple_family` に渡す） | `grep -n -e 'fn capture_capabilities' -e 'fn capture_with_no_above' crates/contract/src/backend_metal.rs` |
| 差し込みの欄 | `imp` module の `Faults::apple_family_no_above`（非公開） | `grep -n 'apple_family_no_above' crates/contract/src/backend_metal.rs` |
| 試験 | `backend_metal::family_answer_tests`。device に触らない | `cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::family_answer_tests` |

## 問いの答えと能力の表の値（1/3）

`highest_apple_family` は、世代 9 から 1 へ順に答えを問い、最初に真を返した世代を返す。どの世代でも偽なら Apple の family なし（`None`）。真を返した後の世代は問わない。上限 `Some(c)` を渡すと、世代が `c` より高い問いは答えの関数を呼ばずに偽とする（`c` が 0 のときはどの世代も偽）。
`Faults::apple_family_no_above` が `Some(c)` のとき、`request_with` は device を作った後に能力の判定の材料を捕捉し直し、その上限を `highest_apple_family` に渡す。上限を渡すのはこの捕捉し直しだけで、捕捉し直しでは世代が `c` より高い family の `supportsFamily` を呼ばない。device を作るときの最初の捕捉（`capture_capabilities`）には上限を渡さない。能力の判定に使うのは捕捉し直した値。

`c` ごとの family の 7 行の値（答えの関数が、上限以下のどの世代の問いにも真を返すとき。下の 2 本目の試験の条件）:

| 鍵 | `c` = 0 | 1〜3 | 4〜5 | 6 | 7〜9 |
| -- | ------- | ---- | ---- | - | ---- |
| `FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX` | `Unlisted` | `NotSupported` | `NotSupported` | `NotSupported` | `S2` |
| `FEATURE_SHADER_F16` | `Unlisted` | `S2` | `S2` | `S2` | `S2` |
| `FEATURE_SUBGROUP` | `Unlisted` | `Unlisted` | `Unlisted` | `Unlisted` | `S2` |
| `FEATURE_SUBGROUP_BARRIER` | `Unlisted` | `Unlisted` | `S2` | `S2` | `S2` |
| `FEATURE_SHADER_FLOAT32_ATOMIC` | `Unlisted` | `Unlisted` | `Unlisted` | `Unlisted` | `S2` |
| `FEATURE_MAPPABLE_PRIMARY_BUFFERS` | `NotSupported` | `S2` | `S2` | `S2` | `S2` |
| `FEATURE_TEXTURE_COMPRESSION_ASTC_HDR` | `Unlisted` | `NotSupported` | `NotSupported` | `S2` | `S2` |

`c` が 0 の捕捉は Apple の family を持たない捕捉と同じで、各行の `without_apple` の値になる。`S2` は `S2`・理由なし・`RuntimeApi`、`NotSupported` は `Unsupported`・`NotSupported`・`RuntimeApi`、`Unlisted` は core の `UNLISTED_FEATURE_QUERY` と同じ値。どの値も `S0` でない。
`FEATURE_VULKAN_EXTERNAL_MEMORY_FD` は、どの `c` でも `Unsupported`・`NoApi`・`RuntimeApi`。

試験（device に触らない）:

| 試験 | 確かめること |
| ---- | ------------ |
| `the_first_yes_is_captured_and_no_call_is_made_above_the_ceiling` | 上限と答えの 7 組で、捕捉する世代と答えの関数を呼んだ世代の並び。上限なしで 6 以下に真なら 6 で `[9, 8, 7, 6]`、上限 6 で 4 以下に真なら 4 で `[6, 5, 4]`、上限 0 なら `None` で 1 回も呼ばない |
| `a_no_above_the_ceiling_gives_the_table_value_and_not_s0` | 上限 `c`（0〜9）を渡しどの問いにも真と答えた捕捉で、family の 7 行が上の表の値で `S0` でなく、`FEATURE_VULKAN_EXTERNAL_MEMORY_FD` が `Unsupported`・`NoApi`・`RuntimeApi` |
| `expected_names_every_family_row_once` | 試験の期待の表の鍵が、能力の表の family の行と同じ並びで 1 対 1 |

確かめ方: `cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::family_answer_tests`（3 件が通る）。

## 答えを差し替えた device の試験（2/3）

`imp` module の `family_no_device_tests` に、`Faults::apple_family_no_above` を付けて `request_with` で作った device の試験を 2 本置く。`cargo test` の既定では流れない。

| 項目 | 値 |
| ---- | -- |
| module | `backend_metal::imp::family_no_device_tests`（macOS でだけビルドされる） |
| `#[ignore]` | `touches the Metal device; run only in a dedicated device session` |

| 試験 | 確かめること |
| ---- | ------------ |
| `a_no_above_the_ceiling_gives_the_table_values_over_the_device` | 上限 `c` が 0〜7 の device で、family の 7 行の `query_ex` が 1/3 の表の値に全行が通った probe の規則（`metal_probe_apply`）と台帳の規則（`metal_ledger_apply`）を当てた値、`query` がその段階。`FEATURE_VULKAN_EXTERNAL_MEMORY_FD` が `Unsupported`・`NoApi`・根拠なし |
| `an_answered_no_is_distinct_from_the_capture_failure` | 上限 0 の device の family の 7 行が 1/3 の表の `c` = 0 の値で、`query` が `Unsupported`。`Faults::capability_capture_fails` の device と、2 つの差し込みを重ねた device の 7 行は `S0`・理由なし・根拠なし |

期待の値は 1/3 の試験と同じ表（`family_answer_tests::EXPECTED`）から取り、device の結果からは作らない。

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::imp::family_no_device_tests`（macOS で 2 件が `ignored` と数えられる）。

## 完了の条件の確かめ（3/3）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-185。ポインタのみ）。

時点のコミット: `2826fc5b`（2/3 のマージの後の main）。`docs/spec` の gitlink: `8b7ee91d`。1/3 の時点のコミット: `c5169097`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 試験の宣言の数 | 時点のコミットの `crates/contract/src/backend_metal.rs` の行頭の `#[test]`・`#[ignore` を `grep -c` で数える | 出力 (1) |
| 2 | 受け手の試験の名前 | 5 本の関数を `git grep -n "fn <名前>("` で 1 本ずつ引く（3 本は `family_answer_tests`、2 本は `family_no_device_tests`） | 出力 (2) |
| 3 | 差し込みの所在 | `highest_apple_family` の署名・`apple_family_no_above` の欄・`capture_with_no_above` の宣言を `git grep -n -F` で引く | 出力 (3) |
| 4 | device に触らない試験 | `family_answer_tests`（`--all-features` と `backend-metal` だけ）・`capability_tests`・`backend_metal_unsafe_count` の 4 コマンド | 出力 (4) |
| 5 | 依存と crates の差 | 1/3 と 2/3 の各 squash で、依存の記録・`crates/core`・契約の crate の `Cargo.toml` と `tests` の差を取り、変えた `crates` のファイルの名前を出す | 出力 (5) |
| 6 | CI | 時点のコミットの main の push の run の結論と job、`family_no_device_tests` の 2 本の `ignored` の行と、`family_answer_tests` の 3 本の `ok` の行を数える | 出力 (6) |

(1)

```text
$ git show 2826fc5b:crates/contract/src/backend_metal.rs | grep -c '^[[:space:]]*#\[test\]'
363
$ git show 2826fc5b:crates/contract/src/backend_metal.rs | grep -c '^[[:space:]]*#\[ignore'
126
```

(2)

```text
$ git grep -n "fn the_first_yes_is_captured_and_no_call_is_made_above_the_ceiling(" 2826fc5b -- crates/contract/src/backend_metal.rs
2826fc5b:crates/contract/src/backend_metal.rs:3133:    fn the_first_yes_is_captured_and_no_call_is_made_above_the_ceiling() {
$ git grep -n "fn a_no_above_the_ceiling_gives_the_table_value_and_not_s0(" 2826fc5b -- crates/contract/src/backend_metal.rs
2826fc5b:crates/contract/src/backend_metal.rs:3160:    fn a_no_above_the_ceiling_gives_the_table_value_and_not_s0() {
$ git grep -n "fn expected_names_every_family_row_once(" 2826fc5b -- crates/contract/src/backend_metal.rs
2826fc5b:crates/contract/src/backend_metal.rs:3183:    fn expected_names_every_family_row_once() {
$ git grep -n "fn a_no_above_the_ceiling_gives_the_table_values_over_the_device(" 2826fc5b -- crates/contract/src/backend_metal.rs
2826fc5b:crates/contract/src/backend_metal.rs:10409:        fn a_no_above_the_ceiling_gives_the_table_values_over_the_device() {
$ git grep -n "fn an_answered_no_is_distinct_from_the_capture_failure(" 2826fc5b -- crates/contract/src/backend_metal.rs
2826fc5b:crates/contract/src/backend_metal.rs:10433:        fn an_answered_no_is_distinct_from_the_capture_failure() {
```

(3)

```text
$ git grep -n -F 'fn highest_apple_family(no_above: Option<u8>, mut supports: impl FnMut(u8) -> bool) -> Option<u8> {' 2826fc5b -- crates/contract/src/backend_metal.rs
2826fc5b:crates/contract/src/backend_metal.rs:2728:fn highest_apple_family(no_above: Option<u8>, mut supports: impl FnMut(u8) -> bool) -> Option<u8> {
$ git grep -n -F 'apple_family_no_above: Option<u8>,' 2826fc5b -- crates/contract/src/backend_metal.rs
2826fc5b:crates/contract/src/backend_metal.rs:3368:        apple_family_no_above: Option<u8>,
$ git grep -n -F 'fn capture_with_no_above(' 2826fc5b -- crates/contract/src/backend_metal.rs
2826fc5b:crates/contract/src/backend_metal.rs:4624:    fn capture_with_no_above(
```

(4)

```text
$ cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::family_answer_tests -- --test-threads=1 2>&1 | grep -E '^(running|test result:)|^test backend_metal::family_answer_tests::'
running 3 tests
test backend_metal::family_answer_tests::a_no_above_the_ceiling_gives_the_table_value_and_not_s0 ... ok
test backend_metal::family_answer_tests::expected_names_every_family_row_once ... ok
test backend_metal::family_answer_tests::the_first_yes_is_captured_and_no_call_is_made_above_the_ceiling ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 594 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::family_answer_tests 2>&1 | grep -E '^(running|test result:)'
running 3 tests
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 198 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::capability_tests 2>&1 | grep -E '^(running|test result:)'
running 8 tests
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 589 filtered out; finished in 0.00s
$ cargo test -p fandhe-silicon-contract --all-features --test backend_metal_unsafe_count 2>&1 | grep -E '^(running|test result:)'
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
```

(5)

```text
$ git diff --stat c5169097^ c5169097 -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml crates/contract/tests
$ git diff --name-only c5169097^ c5169097 -- crates
crates/contract/src/backend_metal.rs
$ git diff --stat 2826fc5b^ 2826fc5b -- Cargo.lock deps-approved.toml Cargo.toml crates/core crates/contract/Cargo.toml crates/contract/tests
$ git diff --name-only 2826fc5b^ 2826fc5b -- crates
crates/contract/src/backend_metal.rs
```

(6)

```text
$ gh run list --branch main --event push --commit 2826fc5b8adf4138a1fa5bfdf847c40f75344584 --workflow ci.yml --json databaseId --jq '.[].databaseId'
45012167343
$ gh run view 45012167343 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
2826fc5b8adf4138a1fa5bfdf847c40f75344584
make verify + build-profiles (macos-latest): success
make verify (fmt + clippy + test): success
make deny (cargo-deny): success
$ gh run view 45012167343 --json jobs --jq '.jobs[]|select(.name=="make verify + build-profiles (macos-latest)")|.databaseId'
137176644997
$ gh run view 45012167343 --job 137176644997 --log | grep -oE 'test backend_metal::imp::family_no_device_tests::(a_no_above_the_ceiling_gives_the_table_values_over_the_device|an_answered_no_is_distinct_from_the_capture_failure) \.\.\. ignored, touches the Metal device; run only in a dedicated device session' | sort | uniq -c
      8 test backend_metal::imp::family_no_device_tests::a_no_above_the_ceiling_gives_the_table_values_over_the_device ... ignored, touches the Metal device; run only in a dedicated device session
      8 test backend_metal::imp::family_no_device_tests::an_answered_no_is_distinct_from_the_capture_failure ... ignored, touches the Metal device; run only in a dedicated device session
$ gh run view 45012167343 --json jobs --jq '.jobs[]|select(.name=="make verify (fmt + clippy + test)")|.databaseId'
137176645060
$ gh run view 45012167343 --job 137176645060 --log | grep -oE 'test backend_metal::family_answer_tests::[a-z_0-9]+ \.\.\. ok' | sort | uniq -c
      8 test backend_metal::family_answer_tests::a_no_above_the_ceiling_gives_the_table_value_and_not_s0 ... ok
      8 test backend_metal::family_answer_tests::expected_names_every_family_row_once ... ok
      8 test backend_metal::family_answer_tests::the_first_yes_is_captured_and_no_call_is_made_above_the_ceiling ... ok
```

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | GPU family の問いの答えの差し込みと能力の表の値の試験を足す | #3812 |
| 2/3 | GPU family の問いの答えを差し替えた device の要る試験を ignore 付きで足す | #3813 |
| 3/3 | 完了の条件の確かめ | #3814 |

## 今の値の補い（base ebafd36d）

`FEATURE_VULKAN_EXTERNAL_MEMORY_FD` の値は、どの `c` でも `Unsupported`・`NoApi`・根拠なし（前は根拠 `RuntimeApi`）。`a_no_above_the_ceiling_gives_the_table_value_and_not_s0` と `a_no_above_the_ceiling_gives_the_table_values_over_the_device` の期待も同じ値に直した。family の 7 行の値は変わらない（TASK-1226。[metal-vulkan-only-feature-query](metal-vulkan-only-feature-query.md)）。

## 今の値の補い（base ec8c26b2）

`FEATURE_SUBGROUP_BARRIER` の行の下限は 7（前は 4）。「問いの答えと能力の表の値（1/3）」の表のこの行は、`c` = 4〜5 と 6 が `S2` → `Unlisted`（`c` = 0・1〜3・7〜9 は変わらない）。`a_no_above_the_ceiling_gives_the_table_value_and_not_s0` と `a_no_above_the_ceiling_gives_the_table_values_over_the_device` の期待も同じ値に直した（TASK-185）。

## 今の値の補い（TASK-1166）

`highest_apple_family` は、世代 10 から 1 へ順に問う（前は 9 から）。`c` = 10 の family の 7 行の値は、`c` = 7〜9 と同じ。上限なしでどの問いにも真なら 10 で止まる。6 以下に真なら 6 で `[10, 9, 8, 7, 6]`。
`the_first_yes_is_captured_and_no_call_is_made_above_the_ceiling` の組は 9 個になった。`a_no_above_the_ceiling_gives_the_table_value_and_not_s0` の上限 `c` は 0〜10（確かめ方は `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::family_answer_tests`）。
