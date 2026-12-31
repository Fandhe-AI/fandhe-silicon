# 利用者が実装した device を具体型へ戻す口（TASK-2929）

`crates/core` の `Device` の supertrait と、`&dyn Device` から実装した型へ戻す関数 `as_custom` の所在と動きをまとめる。
private spec 側の記録に従う（ポインタのみ）。

## 所在

| 名前 | 役割 | 確かめ方 |
| ---- | ---- | -------- |
| `Device: Capabilities + Any`（`crates/core/src/device.rs`） | 利用者も実装できる trait。実装する型は `'static` | 下の試験 |
| `as_custom`（同上） | `&dyn Device` の具体型が `T` なら `Some(&T)`、違えば `None`。`unsafe` なし | doctest と `crates/core/tests/device_as_custom.rs` |
| `crates/upper/tests/custom_device_ports.rs` | 利用者の型を `UpperDevice::new` へ渡せることを確かめる | 下の「確かめ方」 |

## 動き

- 型の照合は `core::any::Any` の `downcast_ref` だけで行う。`Box<dyn Device>` は `&*boxed` で渡す。
- `Device` は閉じていない。利用者の値をそのまま `run_f32_probe` と `UpperDevice::new` へ渡せる。
- 拡張の口を上書きしない型の既定の返し:
    - `fault::inject(device.fault_hooks(), ..)` は `UnsupportedExtensionDefault { op: "fault_hooks" }`
    - `run_f32_probe` は `Unsupported { op, .. }`

## 試験

| 試験 | feature | 確かめること |
| ---- | ------- | ------------ |
| `device_as_custom.rs` の型の一致・不一致・`Box`・同じ型の 2 値 | なし | `Some` と `None` の返し分け |
| 同 `StubDevice` の戻し | `test-support` | `StubDevice` は自分の型だけに `Some` |
| 同 `fault_hooks` の既定 | `fault-injection` | 上の既定の返し |
| 同 `run_f32_probe` への受け渡し | `native-blocking-wait` | `Unsupported` |
| `custom_device_ports.rs` | なし・`native-blocking-wait` | queue・バッファの包み・`wait_blocking` が通る |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test device_as_custom
cargo test -p fandhe-silicon-core --features test-support,fault-injection,native-blocking-wait --test device_as_custom
cargo test -p fandhe-silicon-upper --test custom_device_ports
cargo test -p fandhe-silicon-upper --features native-blocking-wait --test custom_device_ports
```

## 能力の問合せの鍵と値（2/6）

`crates/core/src/capability.rs` に 3 つの鍵と 2 つの値を置く。3 つの鍵は `FEATURE_QUERY_KEYS`・`DOWNLEVEL_QUERY_KEYS`・`LIMIT_QUERY_KEYS`・`TEXTURE_FORMAT_QUERY_KEYS` のどれにも入れない（試験が確かめる）。

| 名前 | 種類 | 値 |
| ---- | ---- | -- |
| `API_DEVICE_AS_CUSTOM` | 鍵 | `api:wgpu/src/api/device.rs:as_custom:40` |
| `API_DEVICE_FROM_CUSTOM` | 鍵 | `api:wgpu/src/api/device.rs:from_custom:46` |
| `API_INSTANCE_FROM_CORE` | 鍵 | `api:wgpu/src/api/instance.rs:from_core:419` |
| `CUSTOM_PORT_AVAILABLE` | 値 | 段階 `S2`・理由なし・根拠 `RuntimeApi` |
| `CORE_PORT_UNSUPPORTED` | 値 | 段階 `Unsupported`・理由 `NoApi`・根拠なし |

### 共通の検査

- `check_custom_ports`（`capability_rule`・feature `test-support`）は、device の 2 つの鍵に `CUSTOM_PORT_AVAILABLE`、`API_INSTANCE_FROM_CORE` に `CORE_PORT_UNSUPPORTED` を `query` と `query_ex` の両方で求める。
- 違反は鍵ごとに `CapabilityRuleViolation::CustomPortMismatch { feature, level, query }` として全部集めて返す。

### 試験用の device

`StubDevice` は 3 つの鍵に上の値を返し、プロファイルと所有形態によらず `check_custom_ports` を通す。

### 試験と確かめ方

`crates/core/tests/capability_custom_ports.rs`（`test-support`）が、鍵と値の等号、鍵の一覧の外にあること、表と試験用の device での合格、行の欠落・理由違い・根拠違い・段階の食い違い・`query` だけの実装の拒否を確かめる。

```sh
cargo test -p fandhe-silicon-core --features test-support --test capability_custom_ports
```

## Metal の返し（3/6）

`crates/contract/src/backend_metal.rs` の `metal_capability_of` が、WebGPU の口の分岐の直後、表と捕捉の値を引く前に 3 つの鍵を返す。`graphics` の有無・捕捉の値・probe の結果・台帳によらず値は同じで、`query`・`query_ex` はこの関数を通る（`metal_capability_with_probe`・`metal_capability_with_ledger` を経ても変わらない）。

| 鍵 | 返す値 |
| -- | ------ |
| `API_DEVICE_AS_CUSTOM`・`API_DEVICE_FROM_CUSTOM` | `CUSTOM_PORT_AVAILABLE` |
| `API_INSTANCE_FROM_CORE` | `CORE_PORT_UNSUPPORTED` |

試験は `custom_port_tests`（device に触れない。どの OS でも流れる）。

| 試験 | feature | 確かめること |
| ---- | ------- | ------------ |
| `custom_ports_return_the_fixed_value_for_every_capture_and_probe` | なし | 全捕捉・全 probe・台帳で値が固定 |
| `custom_ports_are_outside_every_key_list_table_probe_and_ledger` | なし | 鍵の一覧・3 つの表・probe の登録・台帳のどれにも無い |
| `custom_ports_pass_the_common_check` | `test-support` | `check_custom_ports` と `check_query` が通る |
| `other_keys_keep_their_values` | なし・`graphics` | ほかの鍵の値が変わらない |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib custom_port_tests
```

## Metal の device の要る試験（4/6）

`crates/contract/src/backend_metal.rs` の `imp` の中の `custom_port_device_tests` にある（macOS でだけビルドされる）。すべて `#[ignore]` 付きで、`make verify` では流れない。

| 試験 | 開く device | 確かめること | `#[ignore]` |
| ---- | ----------- | ------------ | ----------- |
| `custom_ports_return_the_fixed_value_over_the_device` | `ProductIndependent`（`ComputeOnly`、`graphics` 有効なら `Graphics` も） | 3 つの鍵の `query_ex` が決めた値、`query` が同じ段階 | あり |
| `metal_devices_return_only_to_their_own_type` | `ProductIndependent`・`Shared`（`ComputeOnly`） | `as_custom` が作った型にだけ `Some`、もう一方の Metal の型と利用者の型は `None` | あり |
| `a_user_device_returns_to_its_own_type` | `ProductIndependent`（`ComputeOnly`） | 利用者が実装した device は自分の型に `Some`（値を保つ）、Metal の型は `None`。Metal の device は利用者の型に `None` | あり |
| `custom_port_queries_do_not_change_with_device_state` | `ProductIndependent`（`ComputeOnly`） | 確保・書き込み・空の投入の前後で、3 つの鍵の値と `generation()` が同じ | あり |

provider の戻りは `__backend_unscoped` を通してから `as_custom` に渡す。

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib custom_port_device_tests -- --ignored
```

## 公開の口だけから呼ぶ契約テスト（5/6）

`crates/contract/tests/backend_metal_custom_ports.rs` にある。`required-features` は `backend-metal` と `test-support` で、macOS でだけビルドされる。すべて `#[ignore]` 付きで、`make verify` では流れない。`MetalDeviceProvider::request`・`Device`・`check_custom_ports`・`as_custom` の公開の口だけを使い、`backend_metal` の中の型は使わない。利用者の device は、内側に試験用の device を持つ `UserDevice` で、`Device` の必須のメソッドを内側へ委ねる。

| 試験 | 開く device | 確かめること | `#[ignore]` |
| ---- | ----------- | ------------ | ----------- |
| `custom_ports_return_the_fixed_value_over_the_public_api` | `ProductIndependent`（`ComputeOnly`） | 3 つの鍵の `query_ex` が決めた値、`query` が同じ段階、`check_custom_ports` が `Ok` | あり |
| `metal_device_does_not_return_to_a_user_type` | `ProductIndependent`（`ComputeOnly`） | `as_custom` が利用者の型と試験用の device の型に `None` | あり |
| `a_user_device_returns_to_its_own_type` | `ProductIndependent`（`ComputeOnly`） | 利用者の device は自分の型に `Some`、Metal の device は利用者の型に `None` | あり |
| `custom_ports_are_absent_from_every_query_list` | `ProductIndependent`（`ComputeOnly`） | `query_list` の 4 つの識別のどの行にも 3 つの鍵が無い | あり |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --test backend_metal_custom_ports -- --ignored
```

## 完了の条件の確かめ（6/6）

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-2929。ポインタのみ）。

時点のコミット: `b947d847`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 3 つの鍵の値（core） | `cargo test -p fandhe-silicon-core --features test-support --test capability_custom_ports`。名前は `keys_and_values_are_decided`・`keys_are_distinct_and_outside_key_lists`・`values_pass_the_common_capability_rules`・`check_accepts_the_stub_device_for_every_profile_and_ownership`・`check_rejects_a_wrong_reason_on_from_core` ほか | `test result: ok. 11 passed; 0 failed; 0 ignored` |
| 2 | 3 つの鍵の値（Metal の分岐） | `cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib custom_port_tests`、同じ形に `graphics` を足した組。名前は `custom_ports_return_the_fixed_value_for_every_capture_and_probe`・`custom_ports_are_outside_every_key_list_table_probe_and_ledger`・`custom_ports_pass_the_common_check`・`other_keys_keep_their_values` | 2 組とも `test result: ok. 4 passed; 0 failed` |
| 3 | device の `as_custom` | `cargo test -p fandhe-silicon-core --test device_as_custom`、`--features test-support,fault-injection,native-blocking-wait` を足した組。名前は `matching_type_returns_some_and_other_type_returns_none`・`boxed_device_gives_the_same_result`・`two_values_of_the_same_type_both_return_some`・`stub_device_is_returned_as_its_own_type_only` | 1 組目は `3 passed; 0 failed`、2 組目は `6 passed; 0 failed` |
| 4 | device の `from_custom` | `cargo test -p fandhe-silicon-upper --test custom_device_ports`、`--features native-blocking-wait` を足した組。名前は `custom_device_is_accepted_by_the_upper_layer`・`buffer_from_the_custom_device_can_be_wrapped`・`custom_device_is_returned_as_its_own_type_only`・`wait_blocking_passes_through_the_custom_device` | 1 組目は `3 passed; 0 failed`、2 組目は `4 passed; 0 failed` |
| 5 | 拡張の口を上書きしない型の返し | 3 の 2 組目の中の `device_without_fault_hooks_gets_the_default_error`・`device_without_native_kernels_gets_unsupported_from_the_probe` | 2 つとも `ok`（`6 passed` の内数） |
| 6 | core の `from_core` | 1・2 の `check_rejects_a_wrong_reason_on_from_core`・`keys_and_values_are_decided`・`custom_ports_return_the_fixed_value_for_every_capture_and_probe`。device の要る側は `custom_ports_return_the_fixed_value_over_the_device`（4/6）・`custom_ports_return_the_fixed_value_over_the_public_api`・`custom_ports_are_absent_from_every_query_list`（5/6） | 1・2 の分は `ok`。device の要る 3 つの名前と入力は (7) の `git grep`（`--ignored` は付けていない） |
| 7 | `#[ignore]` 付きの試験の宣言 | `backend_metal.rs` の `custom_port_device_tests` の範囲と `crates/contract/tests/backend_metal_custom_ports.rs` で `grep -c '^[[:space:]]*#\[test\]'`、`grep -c '^[[:space:]]*#\[ignore'`。名前は下の `git grep` | どちらも `#[test]` は 4、`#[ignore` は 4 |
| 8 | 型検査 | `make darwin-clippy`、`cargo clippy -p fandhe-silicon-contract --all-targets --features backend-metal,test-support -- -D warnings` | どちらも終了コード 0 |
| 9 | unsafe の差 0 | 5 つの squash それぞれで `git diff -U0 <c>^ <c> -- '*.rs'` からコメント行を除き `unsafe` を数える。`cargo test -p fandhe-silicon-contract --features backend-metal --test backend_metal_unsafe_count` | 5 つとも 0。個数の試験は `1 passed; 0 failed` |
| 10 | 依存の差 0 | 5 つの squash で `git diff --stat <c>^ <c> -- Cargo.lock deps-approved.toml crates/core/Cargo.toml crates/exec/Cargo.toml crates/upper/Cargo.toml`。`crates/contract/Cargo.toml` の足した行。`make deps-check` | 出力なし。`crates/contract/Cargo.toml` は 5/6 の `[[test]]` の 1 節（`backend_metal_custom_ports`、`required-features = ["backend-metal", "test-support"]`）だけ。`make deps-check` は終了コード 0 |
| 11 | main の push の CI | `gh run view 48223321967 --json conclusion,headSha,jobs`。`e79eaeae` は headSha | run 48223321967 の conclusion `success`、headSha `e79eaeaeaf7ca414ede5bdcd4547748ccd9b6f95`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`make check`・`ci-complete` が `success` |

(9)(10) の `<c>` は 1/6〜5/6 の squash（`8cdbadc4`・`740e86fe`・`8969b9a0`・`43c24a1a`・`e79eaeae`）。

(6)(7) の出力（`git grep -n "fn <名前>…" b947d847 -- crates/core/tests/device_as_custom.rs crates/core/tests/capability_custom_ports.rs crates/upper/tests/custom_device_ports.rs crates/contract/src/backend_metal.rs crates/contract/tests/backend_metal_custom_ports.rs`。上の表の名前をすべて並べた）。

```text
b947d847:crates/contract/src/backend_metal.rs:8557:    fn custom_ports_return_the_fixed_value_for_every_capture_and_probe() {
b947d847:crates/contract/src/backend_metal.rs:8579:    fn custom_ports_are_outside_every_key_list_table_probe_and_ledger() {
b947d847:crates/contract/src/backend_metal.rs:8616:    fn custom_ports_pass_the_common_check() {
b947d847:crates/contract/src/backend_metal.rs:8655:    fn other_keys_keep_their_values() {
b947d847:crates/contract/src/backend_metal.rs:14352:        fn custom_ports_return_the_fixed_value_over_the_device() {
b947d847:crates/contract/src/backend_metal.rs:14372:        fn metal_devices_return_only_to_their_own_type() {
b947d847:crates/contract/src/backend_metal.rs:14390:        fn a_user_device_returns_to_its_own_type() {
b947d847:crates/contract/src/backend_metal.rs:14405:        fn custom_port_queries_do_not_change_with_device_state() {
b947d847:crates/contract/tests/backend_metal_custom_ports.rs:85:fn custom_ports_return_the_fixed_value_over_the_public_api() {
b947d847:crates/contract/tests/backend_metal_custom_ports.rs:97:fn metal_device_does_not_return_to_a_user_type() {
b947d847:crates/contract/tests/backend_metal_custom_ports.rs:106:fn a_user_device_returns_to_its_own_type() {
b947d847:crates/contract/tests/backend_metal_custom_ports.rs:118:fn custom_ports_are_absent_from_every_query_list() {
b947d847:crates/core/tests/capability_custom_ports.rs:47:fn keys_and_values_are_decided() {
b947d847:crates/core/tests/capability_custom_ports.rs:79:fn keys_are_distinct_and_outside_key_lists() {
b947d847:crates/core/tests/capability_custom_ports.rs:92:fn values_pass_the_common_capability_rules() {
b947d847:crates/core/tests/capability_custom_ports.rs:113:fn check_accepts_the_stub_device_for_every_profile_and_ownership() {
b947d847:crates/core/tests/capability_custom_ports.rs:145:fn check_rejects_a_wrong_reason_on_from_core() {
b947d847:crates/core/tests/device_as_custom.rs:238:fn matching_type_returns_some_and_other_type_returns_none() {
b947d847:crates/core/tests/device_as_custom.rs:251:fn boxed_device_gives_the_same_result() {
b947d847:crates/core/tests/device_as_custom.rs:258:fn two_values_of_the_same_type_both_return_some() {
b947d847:crates/core/tests/device_as_custom.rs:266:fn stub_device_is_returned_as_its_own_type_only() {
b947d847:crates/core/tests/device_as_custom.rs:282:fn device_without_fault_hooks_gets_the_default_error() {
b947d847:crates/core/tests/device_as_custom.rs:294:fn device_without_native_kernels_gets_unsupported_from_the_probe() {
b947d847:crates/upper/tests/custom_device_ports.rs:70:fn custom_device_is_accepted_by_the_upper_layer() {
b947d847:crates/upper/tests/custom_device_ports.rs:82:fn buffer_from_the_custom_device_can_be_wrapped() {
b947d847:crates/upper/tests/custom_device_ports.rs:93:fn custom_device_is_returned_as_its_own_type_only() {
b947d847:crates/upper/tests/custom_device_ports.rs:101:fn wait_blocking_passes_through_the_custom_device() {
```

## instance と adapter を具体型へ戻す口（追加の 1/3）

`crates/core/src/instance.rs` に、`&dyn Adapter`・`&dyn Instance<S>` から実装した型へ戻す関数を置く。判定は `core::any::Any` の `downcast_ref` だけで、`unsafe` は無い。feature の条件は無い。

| 名前 | 動き |
| ---- | ---- |
| `as_custom_adapter::<T>(&dyn Adapter)` | 具体型が `T` なら `Some(&T)`、違えば `None`。`&dyn SyncAdapter` もそのまま渡せる |
| `as_custom_instance::<T, S>(&dyn Instance<S>)` | 同じ規則。`S`（表示先の型）は引数から決まるので `_` と書ける |

- `Adapter`・`Instance` は閉じていない。利用者の型に実装でき、その値を `Box<dyn Adapter>`・`Box<dyn Instance>` として扱える。
- 束ねた instance が返す adapter の型は公開していないので、利用者の型を渡すと `None` になる。
- `BundledInstance` は公開の型なので、`as_custom_instance::<BundledInstance, _>` は束ねた instance に `Some` を返す。利用者の型には `None` を返す。

| 試験 | 置き場 | 確かめること |
| ---- | ------ | ------------ |
| `a_user_adapter_returns_only_to_its_own_type` | `crates/core/tests/instance_traits.rs` | 2 つの利用者の型が自分の型にだけ `Some`（値を保つ）。`Box<dyn SyncAdapter>` からも渡せる |
| `a_user_instance_returns_only_to_its_own_type` | 同上 | instance の同じ点 |
| `an_instance_with_a_user_surface_type_returns_to_its_own_type` | 同上 | 表示先の型が利用者の型の instance も戻せる |
| `bundled_adapters_do_not_return_to_a_user_type` | `crates/contract/src/instance/tests.rs` | 束ねた adapter は利用者の型に `None`。束ねた adapter を包む利用者の型は自分の型にだけ `Some` |
| `a_bundled_instance_returns_only_to_its_own_type` | 同上 | 束ねた instance と、それを包む利用者の型の返し分け |

```sh
cargo test -p fandhe-silicon-core --features test-support,sync-request --test instance_traits
cargo test -p fandhe-silicon-contract --features contract-core --lib instance::
```

## instance と adapter の 4 つの鍵と Metal の返し（追加の 2/3）

| 鍵 | 文字列 | 値 |
| -- | ------ | -- |
| `API_ADAPTER_AS_CUSTOM` | `api:wgpu/src/api/adapter.rs:as_custom:141` | `CUSTOM_PORT_AVAILABLE` |
| `API_ADAPTER_FROM_CUSTOM` | `api:wgpu/src/api/adapter.rs:from_custom:147` | 同上 |
| `API_INSTANCE_AS_CUSTOM` | `api:wgpu/src/api/instance.rs:as_custom:440` | 同上 |
| `API_INSTANCE_FROM_CUSTOM` | `api:wgpu/src/api/instance.rs:from_custom:432` | 同上 |

- 4 鍵は機能・downlevel・上限・形式の 4 つの鍵の一覧のどれにも入らない。
- 共通の検査は `check_instance_custom_ports`（`capability_rule`・feature `test-support`）。各鍵の `query` と `query_ex` に `CUSTOM_PORT_AVAILABLE` を求め、違反は `CapabilityRuleViolation::CustomPortMismatch` として全部集めて返す。`check_custom_ports` と `check_render_custom_ports` が見る鍵は変わらない。
- `StubDevice` は、プロファイルと所有形態によらず 4 鍵に上の値を返す。
- Metal は `metal_capability_of` の custom の分岐の並びで、捕捉の値・probe・feature `graphics` の有無によらず 4 鍵に上の値を返す。
- WGSL の言語機能を尋ねる口の鍵も同じ値を返す。この 4 鍵とは別で、背後実装ごとの返しは [wgsl-extensions](./wgsl-extensions.md) に置く。

| 試験 | 置き場 | device |
| ---- | ------ | ------ |
| `capability_instance_custom_ports.rs` の 10 本 | `crates/core/tests/` | 触らない |
| `instance_custom_port_tests` の 4 本 | `crates/contract/src/backend_metal.rs` | 触らない。どの OS でも流れる |
| `instance_custom_ports_return_the_fixed_value_over_the_public_api` | `crates/contract/tests/backend_metal_instance_custom_ports.rs` | 触る（`#[ignore]`・macOS だけ） |
| `instance_custom_ports_are_absent_from_every_query_list` | 同上 | 同上 |
| `a_user_instance_and_adapter_return_to_their_types_and_create_a_metal_device` | 同上 | 同上。利用者の instance と adapter が自分の型へ戻り、その adapter から Metal の device を作れる |

```sh
cargo test -p fandhe-silicon-core --features test-support,sync-request --test capability_instance_custom_ports
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib instance_custom_port_tests
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --test backend_metal_instance_custom_ports -- --ignored
```

## 完了の条件の確かめ（追加の 3/3）

private spec 側の記録に従う（ポインタのみ）。

時点のコミット: `2c1aaa2f`。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 4 つの鍵の値（core） | `cargo test -p fandhe-silicon-core --features test-support,sync-request --test capability_instance_custom_ports`。名前は `keys_and_values_are_decided`・`keys_are_distinct_and_outside_key_lists`・`values_pass_the_common_capability_rules`・`check_accepts_the_decided_table_through_dyn`・`check_accepts_the_stub_device_for_every_profile_and_ownership`・`existing_custom_port_checks_are_unchanged`・`check_rejects_each_missing_row_that_returns_s0`・`check_rejects_each_wrong_value`・`check_rejects_query_and_query_ex_disagreeing`・`check_rejects_query_only_implementations` | `test result: ok. 10 passed; 0 failed; 0 ignored` |
| 2 | 4 つの鍵の値（Metal の分岐） | `cargo test -p fandhe-silicon-contract --features backend-metal,test-support --lib instance_custom_port_tests`、同じ形に `graphics` を足した組。名前は `instance_custom_ports_return_the_fixed_value_for_every_capture_and_probe`・`instance_custom_ports_are_outside_every_key_list_table_probe_and_ledger`・`instance_custom_ports_pass_the_common_check`・`neighbouring_ports_keep_their_values` | 2 組とも `test result: ok. 4 passed; 0 failed` |
| 3 | adapter と instance を戻す関数 | `cargo test -p fandhe-silicon-core --features test-support,sync-request --test instance_traits -- a_user_adapter_returns_only_to_its_own_type a_user_instance_returns_only_to_its_own_type an_instance_with_a_user_surface_type_returns_to_its_own_type`、`cargo test -p fandhe-silicon-core --doc --features sync-request instance` | 試験は `3 passed; 0 failed`。doctest（名前に `instance` を含むもの）は `32 passed; 0 failed` と `compile fail` の `5 passed; 0 failed`。`instance::as_custom_adapter`・`instance::as_custom_instance` は `ok` |
| 4 | 束ねた instance と adapter | `cargo test -p fandhe-silicon-contract --features contract-core --lib -- bundled_adapters_do_not_return_to_a_user_type a_bundled_instance_returns_only_to_its_own_type` | `test result: ok. 2 passed; 0 failed` |
| 5 | `#[ignore]` 付きの試験の宣言 | `crates/contract/tests/backend_metal_instance_custom_ports.rs` で `grep -c '^#\[test\]'`、`grep -c '^#\[ignore'`。名前は `instance_custom_ports_return_the_fixed_value_over_the_public_api`・`instance_custom_ports_are_absent_from_every_query_list`・`a_user_instance_and_adapter_return_to_their_types_and_create_a_metal_device` | `#[test]` は 3、`#[ignore` は 3（`--ignored` は付けていない） |
| 6 | unsafe と依存の差 0 | 2 つの squash（`0bd1bddd`・`91ecf71d`）それぞれで `git diff -U0 <c>^ <c> -- '*.rs'` からコメント行を除き `unsafe` を数える。`git diff --stat <c>^ <c> -- Cargo.lock deps-approved.toml Cargo.toml 'crates/*/Cargo.toml'`。`crates/contract/Cargo.toml` の足した行 | `unsafe` は 2 つとも 0。依存の側の差は `91ecf71d` の `crates/contract/Cargo.toml` の `[[test]]` の 1 節（`backend_metal_instance_custom_ports`、`required-features = ["backend-metal", "sync-request", "test-support"]`）だけ。`0bd1bddd` は出力なし |
| 7 | main の push の CI | `gh run view 51690376002 --json conclusion,headSha,event,jobs`。headSha は `91ecf71d` そのもの | run 51690376002 の event `push`、conclusion `success`、headSha `91ecf71daddc099baea0d3608930f1e377ab5b8e`。`make verify (fmt + clippy + test)`・`make verify + build-profiles (macos-latest)`・`make deny (cargo-deny)`・`make check (editorconfig-checker + shellcheck)`・`wasm32 build + size + node (ubuntu-24.04-arm)`・`hook script tests`（ubuntu-latest・macos-latest）・`ci-complete` が `success`。`PR title (Conventional Commits)` は `skipped` |

表の名前の出力（`git grep -n -e 'fn <名前>(' … 2c1aaa2f -- crates/core/tests/capability_instance_custom_ports.rs crates/core/tests/instance_traits.rs crates/contract/src/backend_metal.rs crates/contract/src/instance/tests.rs crates/contract/tests/backend_metal_instance_custom_ports.rs`）。

```text
2c1aaa2f:crates/contract/src/backend_metal.rs:11153:    fn instance_custom_ports_return_the_fixed_value_for_every_capture_and_probe() {
2c1aaa2f:crates/contract/src/backend_metal.rs:11175:    fn instance_custom_ports_are_outside_every_key_list_table_probe_and_ledger() {
2c1aaa2f:crates/contract/src/backend_metal.rs:11221:    fn instance_custom_ports_pass_the_common_check() {
2c1aaa2f:crates/contract/src/backend_metal.rs:11260:    fn neighbouring_ports_keep_their_values() {
2c1aaa2f:crates/contract/src/instance/tests.rs:1636:fn bundled_adapters_do_not_return_to_a_user_type() {
2c1aaa2f:crates/contract/src/instance/tests.rs:1652:fn a_bundled_instance_returns_only_to_its_own_type() {
2c1aaa2f:crates/contract/tests/backend_metal_instance_custom_ports.rs:117:fn instance_custom_ports_return_the_fixed_value_over_the_public_api() {
2c1aaa2f:crates/contract/tests/backend_metal_instance_custom_ports.rs:131:fn instance_custom_ports_are_absent_from_every_query_list() {
2c1aaa2f:crates/contract/tests/backend_metal_instance_custom_ports.rs:148:fn a_user_instance_and_adapter_return_to_their_types_and_create_a_metal_device() {
2c1aaa2f:crates/core/tests/capability_instance_custom_ports.rs:50:fn keys_and_values_are_decided() {
2c1aaa2f:crates/core/tests/capability_instance_custom_ports.rs:71:fn keys_are_distinct_and_outside_key_lists() {
2c1aaa2f:crates/core/tests/capability_instance_custom_ports.rs:91:fn values_pass_the_common_capability_rules() {
2c1aaa2f:crates/core/tests/capability_instance_custom_ports.rs:101:fn check_accepts_the_decided_table_through_dyn() {
2c1aaa2f:crates/core/tests/capability_instance_custom_ports.rs:108:fn check_accepts_the_stub_device_for_every_profile_and_ownership() {
2c1aaa2f:crates/core/tests/capability_instance_custom_ports.rs:132:fn existing_custom_port_checks_are_unchanged() {
2c1aaa2f:crates/core/tests/capability_instance_custom_ports.rs:144:fn check_rejects_each_missing_row_that_returns_s0() {
2c1aaa2f:crates/core/tests/capability_instance_custom_ports.rs:158:fn check_rejects_each_wrong_value() {
2c1aaa2f:crates/core/tests/capability_instance_custom_ports.rs:202:fn check_rejects_query_and_query_ex_disagreeing() {
2c1aaa2f:crates/core/tests/capability_instance_custom_ports.rs:227:fn check_rejects_query_only_implementations() {
2c1aaa2f:crates/core/tests/instance_traits.rs:325:fn a_user_adapter_returns_only_to_its_own_type() {
2c1aaa2f:crates/core/tests/instance_traits.rs:341:fn a_user_instance_returns_only_to_its_own_type() {
2c1aaa2f:crates/core/tests/instance_traits.rs:354:fn an_instance_with_a_user_surface_type_returns_to_its_own_type() {
```
