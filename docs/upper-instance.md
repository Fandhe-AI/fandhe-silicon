# 上の層の instance の窓口と操作の口の所在（TASK-2389）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2389。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 型 | `UpperInstance<'i>`（`crates/upper/src/instance.rs`）。持つのは `&'i dyn SyncInstance` だけ |
| instance の関数 | `UpperInstance::new`・`enumerate_adapters`・`request_adapter`・`request_device`（`instance.rs`） |
| 操作の口 | `UpperDevice::compute_ops`・`UpperDevice::graphics_ops`（`crates/upper/src/device.rs`） |
| 公開のパス | `fandhe_silicon_upper::UpperInstance`（`lib.rs` から `pub use`）・`fandhe_silicon_upper::UpperDevice` |
| doctest | `UpperInstance` の rustdoc の例、`compute_ops` の rustdoc の例、`lib.rs` の冒頭の `UpperInstance` の有無の例、`UpperDevice` の rustdoc の `graphics_ops` の有無の例 |
| 統合テスト | `crates/upper/tests/upper_instance.rs`・`crates/upper/tests/upper_none_ops.rs` |

## `UpperInstance` の関数ごとの動き

| 関数 | 呼ぶ下の層の操作 | 動き |
| ---- | ---------------- | ---- |
| `new` | なし | `&dyn SyncInstance` を借用で包む |
| `enumerate_adapters` | `SyncInstance::enumerate_adapters` | 1 回呼び、成功も失敗も値のまま返す |
| `request_adapter` | `SyncInstance::request_adapter` | 渡した `AdapterOptions` で 1 回呼び、成功も失敗も値のまま返す |
| `request_device` | `SyncAdapter::request_device` | 渡した adapter を 1 回呼び、成功も失敗も値のまま返す |

- `UpperInstance` は呼び手の instance を借りるだけで、instance を作らない。
- `request_device` は instance を呼ばない。adapter の出どころと、要求の `backend` と adapter の一致は調べない。
- `DeviceRequest` の 3 項目（`backend`・`profile`・`ownership`）は、そのまま adapter に届く。
- 返った device は `UpperDevice::new(&*device)` で包んで使う。

## 操作の口

| 関数 | 呼ぶ契約の操作 | 口があるとき | 口が無いとき |
| ---- | -------------- | ------------ | ------------ |
| `UpperDevice::compute_ops` | `Device::compute()` を 1 回 | その借用をそのまま返す | `ContractError::Unsupported`（`op` は `"compute_ops"`） |
| `UpperDevice::graphics_ops` | `Device::graphics()` を 1 回 | その借用をそのまま返す | `ContractError::Unsupported`（`op` は `"graphics_ops"`） |

- `Unsupported` の `backend` は device の `backend()`。
- 口が無いときに呼ぶ device の操作は、口の問合せと `backend()` だけ。
- 返る借用は、包んだ device が生きる間使える。

## device の破棄

| 項目 | 内容 |
| ---- | ---- |
| 関数 | `UpperDevice::destroy(device: Box<dyn Device>)`（`crates/upper/src/device.rs`）。`self` を受けない |
| 呼ぶ契約の操作 | `Device::destroy` を 1 回。戻りの値は無い |
| 試験 | `crates/upper/tests/upper_device_destroy.rs` |
| doctest | `destroy` の rustdoc の例 |

- `UpperDevice` は device を借りるだけで、落としても device は破棄されない。
- 値を消費するので、呼べるのは 1 回だけ。`UpperDevice` か `Queue` をその後で使うコードはコンパイルできない（最後に使った後なら、変数が残っていても呼べる）。
- 背後実装ごとの動きは、下の層の `Device::destroy` を参照。

| 試験 | 確かめる事 |
| ---- | ---------- |
| `destroy_calls_the_device_destroy_exactly_once` | 呼び出しの記録の `device.destroy` はちょうど 1 行 |
| `dropping_the_box_records_no_destroy` | 呼ばずに `Box` を落とすと、`device.destroy` の行は無い |
| `dropping_the_upper_values_records_no_destroy` | `UpperDevice` と `Queue` を作って落としても、`device.destroy` の行は無い |

## feature

どちらも既定では無効。

| feature | 転送先 | 無効のビルド | doctest |
| ------- | ------ | ------------ | ------- |
| `sync-request` | `fandhe-silicon-core/sync-request` | `UpperInstance` が無い（E0432） | `lib.rs` の `cfg_attr` の例 |
| `graphics` | `fandhe-silicon-core/graphics` | `graphics_ops` が無い（E0599） | `device.rs` の `cfg_attr` の例 |

## 試験

### `crates/upper/tests/upper_instance.rs`

`required-features = ["sync-request"]` なので、feature なしでは組まれない。

| 試験 | 確かめる事 |
| ---- | ---------- |
| `enumerate_adapters_calls_the_instance_once_and_returns_the_list_as_is` | 呼び出しは 1 回で、adapter の並び・失敗の一覧・診断の一覧がそのまま返る |
| `enumerate_adapters_keeps_an_empty_list_with_its_errors` | adapter が空の一覧も、失敗と診断の一覧を持ったまま返る |
| `a_listed_adapter_receives_the_device_request` | 列挙で得た adapter に device の要求が届く |
| `request_adapter_passes_the_options_once_and_returns_the_adapter` | 条件がそのまま 1 回届き、下の層の adapter が返る |
| `request_device_calls_only_the_given_adapter_and_the_device_wraps` | 渡した adapter だけを呼び、instance は呼ばない。返った device は `UpperDevice` で包んで投入できる |
| `request_device_passes_every_field_as_is` | 3 項目がそのまま届く。adapter と違う `backend` の要求もそのまま届く |
| `enumerate_adapters_returns_the_instance_error_as_is` | 列挙の失敗が値のまま返る |
| `request_adapter_returns_the_instance_error_as_is` | adapter の要求の失敗が値のまま返る |
| `request_device_returns_the_adapter_error_as_is` | device の要求の失敗が値のまま返る |

### `crates/upper/tests/upper_none_ops.rs`

| 試験 | feature | 確かめる事 |
| ---- | ------- | ---------- |
| `compute_ops_without_compute_is_unsupported_and_calls_nothing_else` | なし | compute の口が無いと `Unsupported`。呼ぶのは口の問合せと `backend()` だけ |
| `compute_ops_returns_the_operations_of_the_device` | なし | device の compute の口と同じ物が返る |
| `compute_ops_of_a_device_with_compute_only_asks_for_compute` | なし | 口があるときに呼ぶのは `compute()` だけ |
| `cpu_only_device_has_no_operations` | なし | `CpuOnly` の device は操作の口を返さない（描画の側の確かめは `graphics` の下） |
| `graphics_ops_without_graphics_is_unsupported_and_calls_nothing_else` | `graphics` | 描画の口が無いと `Unsupported`。呼ぶのは口の問合せと `backend()` だけ |
| `compute_only_device_has_compute_ops_but_no_graphics_ops` | `graphics` | `ComputeOnly` の device は compute の口だけを返す |
| `graphics_ops_returns_the_operations_of_the_device` | `graphics` | device の描画の口と同じ物が返る |
| `graphics_ops_of_a_device_with_graphics_only_asks_for_graphics` | `graphics` | 口があるときに呼ぶのは `graphics()` だけ |
| `graphics_only_device_has_no_compute_ops` | `graphics` | 描画の口だけを持つ device は `compute_ops` が `Unsupported` |

## 確かめ方

```text
cargo test -p fandhe-silicon-upper --locked --features sync-request --test upper_instance
cargo test -p fandhe-silicon-upper --locked --test upper_none_ops
cargo test -p fandhe-silicon-upper --locked --test upper_device_destroy
cargo test -p fandhe-silicon-upper --locked --features graphics --test upper_none_ops
RUSTC_BOOTSTRAP=1 cargo test -p fandhe-silicon-upper --locked --doc
RUSTC_BOOTSTRAP=1 cargo test -p fandhe-silicon-upper --locked --features sync-request,graphics --doc
cargo clippy -p fandhe-silicon-upper --locked --all-targets --features sync-request -- -D warnings
cargo clippy -p fandhe-silicon-upper --locked --all-targets --features graphics -- -D warnings
make upper-source-check
make upper-layer-check
```

## 完了の条件の確かめ

測った commit は `6b409a78442868a8160926e3b44939de684932ce`。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/6 | #23541 | `8763ac0c19d76312a68828b0ccd7614a7a1fcd9a` |
| 3/6 | #23548 | `2d96719a3ba710128a6e016c0bf599c5b3b5c47b` |
| 4/6 | #23558 | `9eef469e4df5e95cb934cafbb82a61c6cbcd5d59` |
| 5/6 | #23564 | `cdc221fa933e5c77e94ca630a30f5c41279f4e36` |

### コマンドと結果

| コマンド | 終了コード | 結果 |
| -------- | ---------- | ---- |
| `cargo test … --features sync-request --test upper_instance` | 0 | 9 passed; 0 failed; 0 ignored |
| `cargo test … --test upper_none_ops` | 0 | 4 passed; 0 failed; 0 ignored |
| `cargo test … --features graphics --test upper_none_ops` | 0 | 9 passed; 0 failed; 0 ignored |
| `RUSTC_BOOTSTRAP=1 cargo test … --doc` | 0 | 10 passed; 0 failed; 0 ignored と 17 passed; 0 failed; 0 ignored |
| `RUSTC_BOOTSTRAP=1 cargo test … --features sync-request,graphics --doc` | 0 | 13 passed; 0 failed; 0 ignored と 15 passed; 0 failed; 0 ignored |
| `cargo clippy … --features sync-request -- -D warnings` | 0 | 警告なし |
| `cargo clippy … --features graphics -- -D warnings` | 0 | 警告なし |

表の `…` は「確かめ方」のコマンドの `-p fandhe-silicon-upper --locked`（clippy は `--all-targets` も）。

### 依存・`unsafe`・`#[ignore]` の差（各 squash そのものの差）

| squash | `Cargo.toml`・`Cargo.lock`・`deps-approved.toml` の差の行数 | `crates/upper/Cargo.toml` の差 | 依存の 2 節の差 | `unsafe` の行 | `#[ignore` の行 |
| ------ | ---- | ---- | ---- | ---- | ---- |
| `8763ac0c` | 0 | `[features]` と `[[test]]` の行 | なし | 0 | 0 |
| `2d96719a` | 0 | `[features]` の行 | なし | 0 | 0 |
| `9eef469e` | 0 | なし | なし | 0 | 0 |
| `cdc221fa` | 0 | なし | なし | 0 | 0 |

`<squash>` に表の値を入れて数えた。依存の 2 節は `[dependencies]` と `[dev-dependencies]` で、コメントと空行を除いて前後を比べた。`unsafe` の数は `//!` の行を除いたもの。`crates/upper` の行頭の `#[ignore` の属性は 0。

```text
$ git diff --stat <squash>^..<squash> -- Cargo.toml Cargo.lock deps-approved.toml | wc -l
$ git diff <squash>^..<squash> -- crates/upper/Cargo.toml
$ git diff -U0 <squash>^..<squash> -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -v '^[-+]//!' | grep -c unsafe
$ git diff -U0 <squash>^..<squash> | grep -c '^[-+] *#\[ignore'
$ git grep -h '^ *#\[ignore' -- crates/upper | wc -l
```

### `make upper-source-check`・`make upper-layer-check`

```text
$ make upper-source-check
record: commit=6b409a784428 rs_files=9 build_rs=no global_state=0 env_fs=0 table_fns=7 contract_ops=25 contract_calls=3 contract_call_mismatch=0 dispatch_ex=0 failure_constructs=0
ok: upper source scan passed
$ make upper-layer-check
record: commit=6b409a78442868a8160926e3b44939de684932ce rs_files=24 direct_deps=3 forbid=yes unsafe_total=0 chip_deps=0 chip_paths=0 other_deps=0 measure_pkgs=8 measure_contract_pkgs=3 measure_forbidden=0
ok: 24 .rs file(s) and 3 direct dependenc(ies) checked, forbid(unsafe_code) declared, unsafe=0 chip_deps=0 chip_paths=0 other_deps=0 measure_contract_dependents=3 forbidden_features=0
```
