# 描画パイプラインと描画パスを利用者の具体型へ戻す行の能力の問合せ（TASK-867）

描画パイプラインと描画パスの `as_custom` に当たる 2 行を、能力の問合せの鍵と値として `crates/core` に置く。新しい関数・trait は足さない。
private spec 側の記録に従う（ポインタのみ）。

## 所在

| 名前 | 役割 | 確かめ方 |
| ---- | ---- | -------- |
| `API_RENDER_PIPELINE_AS_CUSTOM`・`API_RENDER_PASS_AS_CUSTOM`・`CUSTOM_PORT_AVAILABLE`（`crates/core/src/capability.rs`） | 2 つの鍵と返す値 | 下の試験 |
| `check_render_custom_ports`（`crates/core/src/capability_rule.rs`。`test-support`） | 2 鍵の値の共通の検査 | 下の試験 |
| `StubCaps`・`StubDevice` の返し（`crates/core/src/stub_device.rs`。`test-support`） | 試験用の device が 2 鍵に値を返す | 下の試験 |
| `metal_capability_of`（`crates/contract/src/backend_metal.rs`） | Metal が 2 鍵に値を返す分岐 | 下の「Metal の返し（2/4）」 |
| 試験の module `render_custom_port_tests`（`crates/contract/src/backend_metal.rs`） | device に触れない単体試験 | 下の「Metal の返し（2/4）」 |
| 試験の module `render_custom_port_device_tests`（`crates/contract/src/backend_metal.rs` の `imp` の中） | device の要る試験 | 下の「Metal の device の要る試験（3/4）」 |
| `crates/core/tests/capability_render_custom_ports.rs` | device に触れない統合テスト | 下の「確かめ方」 |
| `crates/contract/tests/backend_metal_render_custom_ports.rs` | 公開の口だけから呼ぶ契約テスト | 下の「公開の口だけから呼ぶ契約テスト（3/4）」 |

## 能力の問合せの鍵と値（1/4）

| 鍵 | 文字列 | 値 |
| -- | ------ | -- |
| `API_RENDER_PIPELINE_AS_CUSTOM` | `api:wgpu/src/api/render_pipeline.rs:as_custom:34` | `CUSTOM_PORT_AVAILABLE`（段階 `S2`・理由なし・根拠 `RuntimeApi`） |
| `API_RENDER_PASS_AS_CUSTOM` | `api:wgpu/src/api/render_pass.rs:as_custom:410` | 同上 |

2 鍵は機能・downlevel・上限・形式の 4 つの鍵の一覧のどれにも入らない。

### 共通の検査

- `check_render_custom_ports(&D)`: `D: Capabilities + ?Sized`
- 照らす条件: 各鍵で `query` の段階が `S2`、`query_ex` の値が `CUSTOM_PORT_AVAILABLE` と等しい
- 違反: `CapabilityRuleViolation::CustomPortMismatch { feature, level, query }` を鍵ごとに全部集めて返す。表に行が無く `S0` を返す実装も違反になる

### 試験用の device

プロファイル・所有形態によらず 2 鍵に `CUSTOM_PORT_AVAILABLE` を返し、`check_render_custom_ports` を通す。既存の `check_custom_ports` の結果は変わらない。

### 試験と確かめ方

試験は、鍵の文字列と値、鍵の一覧との無関係、共通の規則 `check_query`・`check_query_ex`、試験用の device の全プロファイル・所有形態での `Ok`、行の欠落・`Unsupported`・理由違い・根拠違い・`query` と `query_ex` の食い違い・`query` だけの実装の拒否を確かめる。

```sh
cargo test -p fandhe-silicon-core --features test-support --test capability_render_custom_ports
```

## Metal の返し（2/4）

`metal_capability_of` の `API_DEVICE_AS_CUSTOM`・`API_DEVICE_FROM_CUSTOM` の分岐の隣に、2 鍵のとき `CUSTOM_PORT_AVAILABLE` を返す分岐を置く。表と捕捉の値を読まず、捕捉・probe・プロファイル・feature `graphics` の有無によらない固定の値になる。`metal_capability_with_probe`・`metal_capability_with_ledger`・`query`・`query_ex` はこの関数を通るので、どの経路でも同じ値になる。

| 試験 | 確かめる中身 | cfg |
| ---- | ------------ | --- |
| `render_custom_ports_return_the_fixed_value_for_every_capture_and_probe` | 捕捉の値のすべてと probe の 3 通りで、3 つの関数が `CUSTOM_PORT_AVAILABLE` を返す | なし |
| `render_custom_ports_are_outside_every_key_list_table_probe_and_ledger` | 4 つの鍵の一覧・3 つの表・probe の登録・台帳のどこにも無く、ほかの口の鍵と違う | なし |
| `render_custom_ports_pass_the_common_check` | `check_render_custom_ports` と `check_custom_ports` が全組で `Ok` | `test-support` |
| `other_keys_keep_their_values` | custom の 3 鍵・WebGPU の 2 鍵・鍵の一覧の各鍵の値が変わらない | なし |
| `user_device_finds_its_pipeline_by_handle_ids` | 利用者の device を `as_custom` で戻し、`PipelineHandle` の識別で自分の表を引ける。device の識別が違う handle・表に無い識別は引けない。別の型には `None` | なし |
| `user_device_finds_its_render_pass_by_encoder_ids` | 同じことを `RenderEncoder` の識別で確かめる | `graphics` |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib render_custom_port_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,graphics --lib render_custom_port_tests
```

## Metal の device の要る試験（3/4）

`crates/contract/src/backend_metal.rs` の `imp` の中の `render_custom_port_device_tests` にある（macOS でだけビルドされ、`graphics` と `test-support` が要る）。すべて `#[ignore]` 付きで、`make verify` では流れない。利用者の device は、内側に試験用の device を持つ型で、device の識別を `__backend_next_device_id` から取る。

| 試験 | 開く device | 確かめること | `#[ignore]` |
| ---- | ----------- | ------------ | ----------- |
| `render_custom_ports_return_the_fixed_value_over_the_device` | `ProductIndependent`（`ComputeOnly`・`Graphics`） | 2 つの鍵の `query_ex` が `CUSTOM_PORT_AVAILABLE`、`query` が同じ段階、`check_render_custom_ports` が `Ok` | あり |
| `metal_pipeline_handles_are_not_found_in_a_user_table` | `ProductIndependent`（`Graphics`） | Metal が作った `PipelineHandle` の device の識別が利用者のものと違い、同じ識別の項目があっても利用者の表から引けない。利用者が作った handle は引ける。`as_custom` は Metal の device で `MetalDevice` に `Some`・利用者の型に `None`、利用者の device で利用者の型に `Some`・`MetalDevice` に `None` | あり |
| `metal_render_encoders_are_not_found_in_a_user_table` | `ProductIndependent`（`Graphics`） | 描画先から作った `RenderEncoder` について、同じことを確かめる | あり |
| `render_custom_port_queries_do_not_change_with_device_state` | `ProductIndependent`（`Graphics`） | 確保・描画先の作成・パイプラインの作成・記録先の作成の前後で、2 つの鍵の値と `generation()` が同じ | あり |

provider の戻りは `__backend_unscoped` を通してから `as_custom` に渡す。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,graphics --lib render_custom_port_device_tests -- --ignored
```

## 公開の口だけから呼ぶ契約テスト（3/4）

`crates/contract/tests/backend_metal_render_custom_ports.rs` にある。`required-features` は `backend-metal`・`test-support`・`graphics` で、macOS でだけビルドされる。すべて `#[ignore]` 付きで、`make verify` では流れない。`MetalDeviceProvider::request`・`Device`・`GraphicsOps`・`check_render_custom_ports`・`as_custom` の公開の口だけを使い、`backend_metal` の中の型は使わない。利用者の device は、内側に試験用の device を持つ `UserDevice` で、`Device` の必須のメソッドを内側へ委ね、device の識別は `__backend_next_device_id` から取る。

| 試験 | 開く device | 確かめること | `#[ignore]` |
| ---- | ----------- | ------------ | ----------- |
| `render_custom_ports_return_the_fixed_value_over_the_public_api` | `ProductIndependent`（`ComputeOnly`・`Graphics`） | 2 つの鍵の `query_ex` が決めた値、`query` が同じ段階、`check_render_custom_ports` が `Ok` | あり |
| `metal_pipeline_handles_are_not_found_in_a_user_table_over_the_public_api` | `ProductIndependent`（`Graphics`） | Metal が作った `PipelineHandle` は利用者の表から引けず、利用者が作った handle は引ける。`as_custom` は利用者の型と試験用の device の型で期待どおり | あり |
| `metal_render_encoders_are_not_found_in_a_user_table_over_the_public_api` | `ProductIndependent`（`Graphics`） | `RenderEncoder` について同じことを確かめる | あり |
| `render_custom_port_queries_do_not_change_with_device_state_over_the_public_api` | `ProductIndependent`（`Graphics`） | device の状態を変える操作の前後で、2 つの鍵の値と `generation()` が同じ | あり |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,test-support,graphics --test backend_metal_render_custom_ports -- --ignored
```

## 完了の条件の確かめ（4/4）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-867。ポインタのみ）。

時点のコミット: `6b49a59f`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 2 つの鍵の値（core） | `cargo test -p fandhe-silicon-core --features test-support --test capability_render_custom_ports`。名前は `keys_and_values_are_decided`・`keys_are_distinct_and_outside_key_lists`・`values_pass_the_common_capability_rules`・`check_accepts_the_stub_device_for_every_profile_and_ownership`・`check_rejects_a_missing_row_that_returns_s0`・`check_rejects_query_and_query_ex_disagreeing` ほか | `test result: ok. 12 passed; 0 failed; 0 ignored` |
| 2 | 2 つの鍵の値（Metal の分岐） | `cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib render_custom_port_tests`、同じ形に `graphics` を足した組。名前は `render_custom_ports_return_the_fixed_value_for_every_capture_and_probe`・`render_custom_ports_are_outside_every_key_list_table_probe_and_ledger`・`render_custom_ports_pass_the_common_check`・`other_keys_keep_their_values` | 1 組目は `5 passed; 0 failed`、2 組目は `6 passed; 0 failed` |
| 3 | 描画パイプラインの行 | 利用者の表の引きは `user_device_finds_its_pipeline_by_handle_ids`（2 の両方の組）。Metal が作った handle が利用者の表から引けず、Metal の device が利用者の型に `None` を返す側は `#[ignore]` 付きの `metal_pipeline_handles_are_not_found_in_a_user_table`（入力は `ProductIndependent`・`Graphics`）と `metal_pipeline_handles_are_not_found_in_a_user_table_over_the_public_api` | 利用者の表の引きは 2 の組で `ok`。device の要る 2 つの名前と入力は (6) の `git grep`（`--ignored` は付けていない） |
| 4 | 描画パスの行 | 利用者の表の引きは `user_device_finds_its_render_pass_by_encoder_ids`（`graphics` の組）。device の要る側は `#[ignore]` 付きの `metal_render_encoders_are_not_found_in_a_user_table`（入力は `ProductIndependent`・`Graphics`）と `metal_render_encoders_are_not_found_in_a_user_table_over_the_public_api` | 利用者の表の引きは 2 の 2 組目で `ok`。device の要る 2 つの名前と入力は (6) の `git grep`（`--ignored` は付けていない） |
| 5 | device の要る側の値の試験 | `render_custom_ports_return_the_fixed_value_over_the_device`・`render_custom_ports_return_the_fixed_value_over_the_public_api`（入力は `ComputeOnly`・`Graphics`）、状態の前後の `render_custom_port_queries_do_not_change_with_device_state`・`…_over_the_public_api` | 名前と入力は (6) の `git grep`（`--ignored` は付けていない） |
| 6 | `#[ignore]` 付きの試験の宣言 | `backend_metal.rs` の `render_custom_port_device_tests` の範囲と `crates/contract/tests/backend_metal_render_custom_ports.rs` で `grep -c '^[[:space:]]*#\[test\]'`、`grep -c '^[[:space:]]*#\[ignore'`。名前は下の `git grep` | どちらも `#[test]` は 4、`#[ignore` は 4（理由は 8 つとも `touches the Metal device; run only in a dedicated device session`） |
| 7 | 型検査 | `make darwin-clippy`、`cargo clippy -p fandhe-silicon-contract --all-targets --features backend-metal,test-support,graphics -- -D warnings` | どちらも終了コード 0 |
| 8 | unsafe の差 0 | 3 つの squash それぞれで `git diff -U0 <c>^ <c> -- '*.rs'` からコメント行を除き `unsafe` を数える。`cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count` | 3 つとも 0。個数の試験は `1 passed; 0 failed` |
| 9 | 依存の差 0 | 3 つの squash で `git diff --stat <c>^ <c> -- Cargo.lock deps-approved.toml crates/core/Cargo.toml crates/exec/Cargo.toml crates/upper/Cargo.toml`。`crates/contract/Cargo.toml` の足した行。`make deps-check` | 出力なし。`crates/contract/Cargo.toml` は 3/4 の `[[test]]` の 1 節（`backend_metal_render_custom_ports`、`required-features = ["backend-metal", "test-support", "graphics"]`）だけ。`make deps-check` は終了コード 0 |
| 10 | main の push の CI | `gh run view 48938675913 --json conclusion,headSha,jobs`。`git merge-base --is-ancestor 901d6d7b 88f875980bf53bbb757f101d7adbb6d607401801` | run 48938675913 の conclusion `success`、headSha `88f875980bf53bbb757f101d7adbb6d607401801`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`make check (editorconfig-checker + shellcheck)`・`ci-complete` が `success`。`901d6d7b` はその headSha の祖先（終了コード 0） |

(8)(9) の `<c>` は 1/4〜3/4 の squash（`bbb70565`・`e9f6927f`・`901d6d7b`）。

(1)〜(6) の出力（`git grep -n -E "fn (<名前>)\(" 6b49a59f -- crates/core/tests/capability_render_custom_ports.rs crates/contract/src/backend_metal.rs crates/contract/tests/backend_metal_render_custom_ports.rs`。上の表の名前をすべて並べた）。

```text
6b49a59f:crates/contract/src/backend_metal.rs:9740:    fn render_custom_ports_return_the_fixed_value_for_every_capture_and_probe(
6b49a59f:crates/contract/src/backend_metal.rs:9762:    fn render_custom_ports_are_outside_every_key_list_table_probe_and_ledger(
6b49a59f:crates/contract/src/backend_metal.rs:9802:    fn render_custom_ports_pass_the_common_check(
6b49a59f:crates/contract/src/backend_metal.rs:9837:    fn other_keys_keep_their_values(
6b49a59f:crates/contract/src/backend_metal.rs:10098:    fn user_device_finds_its_pipeline_by_handle_ids(
6b49a59f:crates/contract/src/backend_metal.rs:10119:    fn user_device_finds_its_render_pass_by_encoder_ids(
6b49a59f:crates/contract/src/backend_metal.rs:18694:        fn render_custom_ports_return_the_fixed_value_over_the_device(
6b49a59f:crates/contract/src/backend_metal.rs:18714:        fn metal_pipeline_handles_are_not_found_in_a_user_table(
6b49a59f:crates/contract/src/backend_metal.rs:18745:        fn metal_render_encoders_are_not_found_in_a_user_table(
6b49a59f:crates/contract/src/backend_metal.rs:18774:        fn render_custom_port_queries_do_not_change_with_device_state(
6b49a59f:crates/contract/tests/backend_metal_render_custom_ports.rs:140:fn render_custom_ports_return_the_fixed_value_over_the_public_api(
6b49a59f:crates/contract/tests/backend_metal_render_custom_ports.rs:160:fn metal_pipeline_handles_are_not_found_in_a_user_table_over_the_public_api(
6b49a59f:crates/contract/tests/backend_metal_render_custom_ports.rs:189:fn metal_render_encoders_are_not_found_in_a_user_table_over_the_public_api(
6b49a59f:crates/contract/tests/backend_metal_render_custom_ports.rs:216:fn render_custom_port_queries_do_not_change_with_device_state_over_the_public_api(
6b49a59f:crates/core/tests/capability_render_custom_ports.rs:43:fn keys_and_values_are_decided(
6b49a59f:crates/core/tests/capability_render_custom_ports.rs:63:fn keys_are_distinct_and_outside_key_lists(
6b49a59f:crates/core/tests/capability_render_custom_ports.rs:76:fn values_pass_the_common_capability_rules(
6b49a59f:crates/core/tests/capability_render_custom_ports.rs:93:fn check_accepts_the_stub_device_for_every_profile_and_ownership(
6b49a59f:crates/core/tests/capability_render_custom_ports.rs:128:fn check_rejects_a_missing_row_that_returns_s0(
6b49a59f:crates/core/tests/capability_render_custom_ports.rs:190:fn check_rejects_query_and_query_ex_disagreeing(
```
