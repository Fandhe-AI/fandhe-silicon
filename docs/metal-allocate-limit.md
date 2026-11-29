# Metal の背後実装の確保の上限と模擬の OOM の後の継続の試験（TASK-315）の所在と本リポの現状

TASK-315 の作業のうち、所在と本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-315。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 確保の上限の検査 | `crates/contract/src/backend_metal.rs` の `imp` の `validate_allocation_request`。`MemoryOps::allocate` が、再利用の一覧を見る前と Metal の確保 API（`newBufferWithLength_options`）を呼ぶ前に呼ぶ | `grep -n 'fn validate_allocation_request\|validate_allocation_request(byte_len' crates/contract/src/backend_metal.rs` |
| 確保 API の呼び出しの回数 | 同ファイルの `MetalDevice` の欄 `native_allocation_calls` と、試験専用の口 `test_native_allocation_calls`（どちらも `#[cfg(test)]`。製品のビルドには無い） | `grep -n 'native_allocation_calls' crates/contract/src/backend_metal.rs` |
| 試験 | 同ファイルの `imp` の `allocate_limit_device_tests` | 下の「確かめ方」 |

## 上限の確保の device の要る試験（1/3）

`allocate` は、試験のビルドだけで、Metal の確保 API を呼ぶ直前に確保 API の呼び出しの回数を 1 つ増やす。

device に触る試験で、どれも `#[ignore]` を付けてあり、既定では流れない（実行の結果の `ignored` の件数に数えられる）。device は具体型で作り、上限（`limits().max_buffer_bytes`）は 1 MiB（1,048,576 バイト）か、Metal の `maxBufferLength` の値。

lib の `backend_metal::imp::allocate_limit_device_tests`:

| 試験 | 上限 | 呼ぶ口 | 照らす値 |
| ---- | ---- | ------ | -------- |
| `one_byte_over_the_limit_is_rejected_before_the_native_call` | 1 MiB | 上限 + 1 バイトの `allocate` | `InvalidArgument("allocation size (1048577) exceeds max_buffer_bytes (1048576)")`。確保 API の呼び出しは 0 回。バッファの表・再利用の一覧・遅延解放の一覧は 0 件 |
| `an_allocation_at_the_limit_succeeds_with_one_native_call` | 1 MiB | 上限ちょうどの `allocate` | `Ok` で、ハンドルの `size()` は 1,048,576。確保 API の呼び出しは 1 回 |
| `a_rejected_allocation_leaves_the_next_one_at_the_limit_working` | 1 MiB | 上限 + 1 バイトの `allocate` を 2 回、続けて上限ちょうどの `allocate` | 2 回とも上の `InvalidArgument` で、その時点の確保 API の呼び出しは 0 回。続く確保は `Ok` で、`size()` は 1,048,576、確保 API の呼び出しは 1 回 |
| `one_byte_over_the_native_limit_is_rejected_before_the_native_call` | `maxBufferLength` | 上限 + 1 バイトの `allocate` | 上限の値を載せた `InvalidArgument`。確保 API の呼び出しは 0 回、バッファの表は 0 件 |

| 項目 | 値 |
| ---- | -- |
| module | `allocate_limit_device_tests`（`crates/contract/src/backend_metal.rs` の `imp` の中） |
| `cfg` | `#[cfg(test)]` |
| `#[ignore]` | `touches the Metal device; run only in a dedicated device session` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::imp::allocate_limit_device_tests
cargo test -p fandhe-silicon-contract --test backend_metal_unsafe_count --test backend_metal_no_recording
```

1 本目は、実行の結果の `ignored` の件数を見る（macOS 以外では 0 件）。

## 模擬の OOM の後の継続の device の要る試験（2/3）

device に触る試験で、`#[ignore]` を付けてあり、既定では流れない（実行の結果の `ignored` の件数に数えられる）。device は具体型で作り（上限は 1 MiB）、故障の差し込みのデコレータ `FaultInjecting` を 2 つかぶせる（筋書きが `PassThrough` のものと `AllocationFails` のもの）。確保はどれも 16 バイトで、デコレータの `allocate_with` 越しに呼ぶ。投入はデコレータの `submit_with` 越しに呼ぶ。`wait_blocking` は 5 秒の上限つきで呼ぶ。

lib の `backend_metal::imp::oom_device_tests` の `the_third_allocation_fails_and_the_device_keeps_working`。表の「4 つの数」は (遅延解放の件数, 再利用の一覧から取り出した回数, 再利用の一覧の件数, 確保 API の呼び出しの回数)。

| 順 | 呼ぶ口 | 照らす値 |
| -- | ------ | -------- |
| 1 | `PassThrough` 越しに 1 回目の確保をして `free` する | 4 つの数は (0, 0, 1, 1) |
| 2 | `PassThrough` 越しに 2 回目の確保をする | 4 つの数は (0, 1, 0, 1) |
| 3 | 確定を遅らせてから、2 回目のバッファの 0 埋めを 1 つ持つ投入をし、2 回目のバッファを `free` する | 投入の `poll` は `Pending`。4 つの数は (1, 1, 0, 1) |
| 4 | `AllocationFails` 越しに 3 回目の確保をする | `AllocationFailed { requested_bytes: 16 }`。4 つの数は 3 と同じ |
| 5 | `PassThrough` 越しに 4 回目の確保をする | `Ok` で、`size()` は 16。4 つの数は (1, 1, 0, 2) |
| 6 | 遅らせた確定を流し、3 の投入の `wait_blocking` と `poll` を呼ぶ | `wait_blocking` は `Ok(())`、`poll` は `Complete`。4 つの数は (0, 1, 1, 2) |
| 7 | 4 回目のバッファに 0 から 15 の並びを `upload` し、`PassThrough` 越しに 5 回目の確保をする | 4 つの数は (0, 2, 0, 2) |
| 8 | `PassThrough` 越しに 4 回目から 5 回目へのコピーを 1 つ持つ投入をし、`wait_blocking`・`poll`・`download_blocking` を呼ぶ | `wait_blocking` は `Ok(())`、`poll` は `Complete`、5 回目のバッファの読み戻しは 0 から 15 の並びと一致する。`PassThrough` の `submit_call_count()` は 2、`AllocationFails` の `submit_call_count()` は 0 |

| 項目 | 値 |
| ---- | -- |
| module | `oom_device_tests`（`crates/contract/src/backend_metal.rs` の `imp` の中） |
| `cfg` | `#[cfg(all(test, feature = "native-blocking-wait", feature = "fault-injection"))]` |
| `#[ignore]` | `touches the Metal device; run only in a dedicated device session` |

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,native-blocking-wait,fault-injection --lib backend_metal::imp::oom_device_tests
```

実行の結果の `ignored` の件数を見る（macOS 以外では 0 件）。

## 完了の条件の確かめ（3/3）

（注: 2026-11-30 に `wasm-macos`〔macos-latest〕は `wasm-arm64`〔ubuntu-24.04-arm〕に置き換えた。以下の記録の check 名 `wasm32 build + size + node (macos-latest)` は当時のジョブ名）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-315。ポインタのみ）。

時点のコミット: `b2757ae4`。`docs/spec` の gitlink は `ac56f928301ffca0c15d857b56302916a3cce0fb`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| (1) | 試験の宣言 | `b2757ae4` の `crates/contract/src/backend_metal.rs` の 2 つの module の所在と、行頭の `#[ignore` の数 | 出力 (1) |
| (2) | 受け手の試験の名前 | `git grep -n` で 5 つの関数名を 1 つずつ引く | 出力 (2) |
| (3) | 計数の所在 | `git grep -n -F` で 3 つの字句を引く | 出力 (3) |
| (4) | device に触らない試験 | `cargo test -p fandhe-silicon-contract` の実行 | 出力 (4) |
| (5) | 依存と crates の差 | `48805173^` からの差 | 出力 (5) |
| (6) | CI | 2/3 のマージの後の main の push の run | 出力 (6) |

`48805173` は 1/3 の squash のコミットで、`48805173^` はその親。(4) の `cargo test` は作業木で流した。

出力 (1):

```text
$ git grep -n -F 'mod allocate_limit_device_tests {' b2757ae4 -- crates/contract/src/backend_metal.rs
b2757ae4:crates/contract/src/backend_metal.rs:10892:    mod allocate_limit_device_tests {
$ git grep -n -F 'mod oom_device_tests {' b2757ae4 -- crates/contract/src/backend_metal.rs
b2757ae4:crates/contract/src/backend_metal.rs:11002:    mod oom_device_tests {
$ git show b2757ae4:crates/contract/src/backend_metal.rs | grep -c '^[[:space:]]*#\[ignore'
124
```

出力 (2):

```text
$ git grep -n "fn one_byte_over_the_limit_is_rejected_before_the_native_call(" b2757ae4 -- crates/contract/src/backend_metal.rs
b2757ae4:crates/contract/src/backend_metal.rs:10937:        fn one_byte_over_the_limit_is_rejected_before_the_native_call() {
$ git grep -n "fn an_allocation_at_the_limit_succeeds_with_one_native_call(" b2757ae4 -- crates/contract/src/backend_metal.rs
b2757ae4:crates/contract/src/backend_metal.rs:10953:        fn an_allocation_at_the_limit_succeeds_with_one_native_call() {
$ git grep -n "fn a_rejected_allocation_leaves_the_next_one_at_the_limit_working(" b2757ae4 -- crates/contract/src/backend_metal.rs
b2757ae4:crates/contract/src/backend_metal.rs:10964:        fn a_rejected_allocation_leaves_the_next_one_at_the_limit_working() {
$ git grep -n "fn one_byte_over_the_native_limit_is_rejected_before_the_native_call(" b2757ae4 -- crates/contract/src/backend_metal.rs
b2757ae4:crates/contract/src/backend_metal.rs:10985:        fn one_byte_over_the_native_limit_is_rejected_before_the_native_call() {
$ git grep -n "fn the_third_allocation_fails_and_the_device_keeps_working(" b2757ae4 -- crates/contract/src/backend_metal.rs
b2757ae4:crates/contract/src/backend_metal.rs:11071:        fn the_third_allocation_fails_and_the_device_keeps_working() {
```

出力 (3):

```text
$ git grep -n -F 'self.native_allocation_calls.fetch_add(1, Ordering::SeqCst);' b2757ae4 -- crates/contract/src/backend_metal.rs
b2757ae4:crates/contract/src/backend_metal.rs:5990:                    self.native_allocation_calls.fetch_add(1, Ordering::SeqCst);
$ git grep -n -F 'fn test_native_allocation_calls(&self) -> u64 {' b2757ae4 -- crates/contract/src/backend_metal.rs
b2757ae4:crates/contract/src/backend_metal.rs:4250:        fn test_native_allocation_calls(&self) -> u64 {
$ git grep -n -F 'validate_allocation_request(byte_len, self.limits.max_buffer_bytes)?;' b2757ae4 -- crates/contract/src/backend_metal.rs
b2757ae4:crates/contract/src/backend_metal.rs:5972:            validate_allocation_request(byte_len, self.limits.max_buffer_bytes)?;
```

出力 (4):

```text
$ cargo test -p fandhe-silicon-contract --test backend_metal_unsafe_count --test backend_metal_no_recording 2>&1 | grep -E '^(running|test result:)'
running 9 tests
test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
running 1 test
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
```

出力 (5):

```text
$ git diff --stat 48805173^ b2757ae4 -- Cargo.lock deps-approved.toml Cargo.toml crates/contract/Cargo.toml crates/core crates/contract/tests
```

出力 (6):

```text
$ gh run list --branch main --event push --commit b2757ae4685368d3e7c064d4d0f006f983caea66 --workflow ci.yml --json databaseId --jq '.[].databaseId'
44951833083
$ gh run view 44951833083 --json conclusion,headSha,jobs --jq '.conclusion, .headSha, (.jobs[]|select(.name|test("^make (verify|deny)"))|"\(.name): \(.conclusion)")'
success
b2757ae4685368d3e7c064d4d0f006f983caea66
make deny (cargo-deny): success
make verify (fmt + clippy + test): success
make verify + build-profiles (macos-latest): success
$ gh run view 44951833083 --json jobs --jq '.jobs[]|select(.name|test("macos"))|"\(.databaseId) \(.name)"'
136991273384 wasm32 build + size + node (macos-latest)
136991273530 hook script tests (macos-latest)
136991273560 make verify + build-profiles (macos-latest)
$ gh run view 44951833083 --job 136991273560 --log | grep -oE '(allocate_limit_device_tests|oom_device_tests)::[a-z_]+ \.\.\. (ok|ignored, touches the Metal device; run only in a dedicated device session)' | sort | uniq -c
      8 allocate_limit_device_tests::a_rejected_allocation_leaves_the_next_one_at_the_limit_working ... ignored, touches the Metal device; run only in a dedicated device session
      8 allocate_limit_device_tests::an_allocation_at_the_limit_succeeds_with_one_native_call ... ignored, touches the Metal device; run only in a dedicated device session
      8 allocate_limit_device_tests::one_byte_over_the_limit_is_rejected_before_the_native_call ... ignored, touches the Metal device; run only in a dedicated device session
      8 allocate_limit_device_tests::one_byte_over_the_native_limit_is_rejected_before_the_native_call ... ignored, touches the Metal device; run only in a dedicated device session
      2 oom_device_tests::the_third_allocation_fails_and_the_device_keeps_working ... ignored, touches the Metal device; run only in a dedicated device session
```
