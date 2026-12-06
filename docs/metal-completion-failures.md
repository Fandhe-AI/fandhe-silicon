# Metal の背後実装の完了不明の模擬（TASK-279）の所在と本リポの現状

TASK-279 の作業のうち、Metal の device の queue に完了不明の差し込みを被せ、`wait_blocking` の `Timeout` と、100 ミリ秒以上たった後の `poll_ex` の `Unknown` を、
ほかの失敗の値と戻り値だけで区別できることを照らす試験の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-279。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| デコレータ | `crates/core/src/fault/decorator.rs` の `FaultInjecting`・`FaultScript::CompletionUnknown`（`wait_blocking_with`・`poll_ex_with`） | `git grep -n "CompletionUnknown" -- crates/core/src/fault/decorator.rs` |
| 門 | [metal-fault-gate](metal-fault-gate.md) | 同左 |
| `wait_blocking` | [metal-wait-blocking](metal-wait-blocking.md) | 同左 |
| `poll`・`poll_ex` | [metal-poll-lost](metal-poll-lost.md) | 同左 |
| 能力不足の模擬 | [metal-capability-insufficient](metal-capability-insufficient.md) | 同左 |
| 初期化の失敗の差し込み | [metal-device-request](metal-device-request.md) | 同左 |
| 試験 | `crates/contract/tests/backend_metal_completion_failures.rs` | 下の「device の要る試験（1/2）」 |

## device の要る試験（1/2）

公開の口（`Device::queue`・`Device::memory`・`Device::fault_hooks`）と、デコレータの `wait_blocking_with`・`poll_ex_with`・`create_pipeline_with` を呼ぶ統合の試験。
どの試験も本体を別のスレッドで流し、30 秒で打ち切る。経過時間は下限（100 ミリ秒以上）と、投入直後の 2 回の境（250 ミリ秒未満）、全体の 30 秒の打ち切りだけを照らす。
device に投入した作業は、どちらの試験も終わりまでに本物の queue で完了まで待つ（ロストの前、または門を開けた後）。

| 試験 | 呼ぶ口 | 照らす値 |
| ---- | ------ | -------- |
| `a_completion_unknown_wait_is_distinct_from_the_other_failures_over_the_metal_device` | 空の投入を完了まで待った後、筋書き `PassThrough`・`CompletionUnknown` で `wait_blocking(token, Some(100ms))` を呼ぶ。内側に device を置いた能力不足の模擬の生成、筋書き `RuntimeError` の `poll_ex`、初期化の失敗の差し込みの `request`、模擬のロストの後の `allocate`・`poll_ex`・`poll` を呼ぶ | `PassThrough` は内側を 1 回呼んで `Ok(())`。`CompletionUnknown` は内側を 0 回呼んで `Err(Timeout)`。`Timeout` は能力不足・初期化の失敗・ロストの値と等しくなく、種類は順に `CompletionUnknown`・`Capability`・`Initialization`・`Runtime`・`DeviceLost`（`poll_ex` の `RuntimeError`・`Lost` の種類を含む）で互いに異なる。ロストの後の `poll`・`poll_ex` は `Lost` |
| `a_completion_unknown_poll_ex_stays_unknown_after_the_wait_limit_over_the_metal_device` | `arm_gate` で止めた空の投入に、筋書き `PassThrough`・`CompletionUnknown` で `poll_ex` を投入の直後と 100 ミリ秒以上たった後に呼ぶ。門を開けて `wait_blocking(token, None)` の後にも呼ぶ | `CompletionUnknown` は直後も 100 ミリ秒以上たった後も内側を 0 回呼んで `Unknown`（種類は `CompletionUnknown`、`Pending`・`Complete` と異なる）。`PassThrough` は直後は `Pending`（直後の 2 回は投入から 250 ミリ秒未満に収まる）、100 ミリ秒以上たった後は `Pending` か `Complete`（門が一定の時間で自動に開くため、どちらかだけとは照らさない）で、門を開けて完了を待つと `Complete`。`CompletionUnknown` は内側が完了した後も `Unknown` |

| 項目 | 値 |
| ---- | -- |
| ファイル | `crates/contract/tests/backend_metal_completion_failures.rs` |
| `required-features` | `backend-metal`・`fault-injection`・`native-blocking-wait`（`crates/contract/Cargo.toml` の `[[test]]`） |
| cfg | `target_os = "macos"`（macOS 以外では 0 件） |
| ignore の理由 | `touches the Metal device; run only in a dedicated device session` |

## 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-metal,fault-injection,native-blocking-wait --test backend_metal_completion_failures
```

macOS 以外では 0 件。macOS で device の無い環境では 2 件が `ignored` と数えられる。device のある macOS では `-- --ignored` を付けて流す。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/2 | 完了不明の待ちと他の失敗の区別・100 ミリ秒後の `poll_ex` の `Unknown` の device の要る試験を足す | #4090 |

## 完了の条件の確かめ（2/2）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-279。ポインタのみ）。以下は時点のコミットに ref を付けて流したコマンドと出力。

### 時点のコミット

`26e4f99a0947d4d7d11af643b8277ff1d41ac636`

### 試験の名前

```sh
git grep -n "fn <名前>" 26e4f99a -- crates/contract/tests/backend_metal_completion_failures.rs
```

```text
26e4f99a:crates/contract/tests/backend_metal_completion_failures.rs:112:fn a_completion_unknown_wait_is_distinct_from_the_other_failures_over_the_metal_device() {
26e4f99a:crates/contract/tests/backend_metal_completion_failures.rs:231:fn a_completion_unknown_poll_ex_stays_unknown_after_the_wait_limit_over_the_metal_device() {
```

### ignore の数

```sh
git grep -c '#\[ignore' 26e4f99a -- crates/contract/tests/backend_metal_completion_failures.rs
```

```text
26e4f99a:crates/contract/tests/backend_metal_completion_failures.rs:2
```

device の無い macOS の CI（main の push の run `47628238820` の `make verify + build-profiles (macos-latest)`）のログでは、この試験のバイナリが次の行で数えられた。

```text
running 2 tests
test a_completion_unknown_poll_ex_stays_unknown_after_the_wait_limit_over_the_metal_device ... ignored, touches the Metal device; run only in a dedicated device session
test a_completion_unknown_wait_is_distinct_from_the_other_failures_over_the_metal_device ... ignored, touches the Metal device; run only in a dedicated device session

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out
```

### unsafe の個数の試験と依存の記録の差

```sh
git diff --stat 3d832a24 26e4f99a -- crates/contract/tests/backend_metal_unsafe_count.rs Cargo.lock deps-approved.toml
```

出力は空。変更ファイルは次のとおり。

```sh
git diff --name-only 3d832a24 26e4f99a
```

```text
CLAUDE.md
README.md
crates/contract/Cargo.toml
crates/contract/tests/backend_metal_completion_failures.rs
docs/metal-completion-failures.md
```

### CI の run

```sh
gh run view 47628238820 --json conclusion,headSha
```

```json
{"conclusion":"success","headSha":"26e4f99a0947d4d7d11af643b8277ff1d41ac636"}
```
