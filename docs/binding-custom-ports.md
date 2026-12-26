# 束縛の組・束縛の組の配置・パイプラインの配置を利用者の具体型へ戻す行の能力の問合せ（TASK-430）

束縛の組・束縛の組の配置・パイプラインの配置の `as_custom` に当たる 3 行を、能力の問合せの鍵と値として `crates/core` に置く。取り出しの関数・型・trait は無い。
private spec 側の記録に従う（ポインタのみ）。

## 所在

| 名前 | 役割 |
| ---- | ---- |
| `API_BIND_GROUP_AS_CUSTOM`・`API_BIND_GROUP_LAYOUT_AS_CUSTOM`・`API_PIPELINE_LAYOUT_AS_CUSTOM`・`NATIVE_PORT_NO_API`（`crates/core/src/capability.rs`） | 3 つの鍵と返す値 |
| `check_binding_custom_ports`（`crates/core/src/capability_rule.rs`。`test-support`） | 3 鍵の値の共通の検査 |
| `StubCaps`・`StubDevice` の返し（`crates/core/src/stub_device.rs`。`test-support`） | 試験用の device が 3 鍵に値を返す |

## 鍵と値

| 鍵 | 文字列 | 値 |
| -- | ------ | -- |
| `API_BIND_GROUP_AS_CUSTOM` | `api:wgpu/src/api/bind_group.rs:as_custom:23` | `NATIVE_PORT_NO_API`（段階 `Unsupported`・理由 `NoApi`・根拠なし） |
| `API_BIND_GROUP_LAYOUT_AS_CUSTOM` | `api:wgpu/src/api/bind_group_layout.rs:as_custom:26` | 同上 |
| `API_PIPELINE_LAYOUT_AS_CUSTOM` | `api:wgpu/src/api/pipeline_layout.rs:as_custom:21` | 同上 |

- 3 鍵は機能・downlevel・上限・形式の 4 つの鍵の一覧のどれにも入らない
- `check_binding_custom_ports(&D)` は、各鍵で `query` の段階が `Unsupported`、`query_ex` の値が `NATIVE_PORT_NO_API` と等しいことを照らす。違反は `CapabilityRuleViolation::CustomPortMismatch { feature, level, query }` を鍵ごとに全部集めて返す。鍵を知らない実装が返す `UNLISTED_FEATURE_QUERY`（理由 `UnknownFeature`）も違反になる
- 試験用の device は、`backend`・プロファイルによらず 3 鍵に同じ値を返す

```sh
cargo test -p fandhe-silicon-core --features test-support --test capability_binding_custom_ports
```

## CUDA の返し（TASK-453）

`cuda_capability_of`（`crates/contract/src/backend_cuda.rs`）が、表と捕捉の値を読まずに 3 鍵へ `NATIVE_PORT_NO_API` を返す。probe の結果・プロファイル・feature によらない。

| 試験 | 確かめる中身 | `#[ignore]` |
| ---- | ------------ | ----------- |
| `binding_custom_ports_are_no_api_for_every_capture_and_probe` | 捕捉の値のすべてと probe の 3 通りで `NATIVE_PORT_NO_API` を返す | なし |
| `binding_custom_ports_are_outside_every_table` | 機能の表・probe の登録のどこにも無い | なし |
| `binding_custom_ports_are_no_api_over_the_device`（`crates/contract/tests/backend_cuda_capability.rs`） | 開いた device で同じ値を返し、`check_binding_custom_ports` が `Ok` | あり |

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib binding_custom_ports
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --test backend_cuda_capability binding_custom_ports -- --ignored
```

## Metal の返し

`metal_capability_of`（`crates/contract/src/backend_metal.rs`）が、表と捕捉の値を読まずに 3 鍵へ `NATIVE_PORT_NO_API` を返す。`query`・`query_ex` はこの関数を通るので、捕捉の失敗・probe の結果・プロファイル・feature によらない。

| 試験 | 確かめる中身 | `#[ignore]` |
| ---- | ------------ | ----------- |
| `binding_custom_ports_are_no_api_for_every_capture_and_probe` | 捕捉の値のすべてと probe の 3 通りで、表・probe・台帳の 3 つの関数が `NATIVE_PORT_NO_API` を返す | なし |
| `binding_custom_ports_are_outside_every_table_probe_and_ledger` | 4 つの表・probe の登録・台帳のどこにも無い | なし |
| `binding_custom_ports_are_no_api_over_the_device`（`crates/contract/tests/backend_metal_capability.rs`） | 開いた device で同じ値を返し、`check_binding_custom_ports` が `Ok` | あり |

```sh
cargo test -p fandhe-silicon-contract --features backend-metal --lib binding_custom_port
cargo test -p fandhe-silicon-contract --features backend-metal,test-support --test backend_metal_capability binding_custom_ports -- --ignored
```

## Metal の返しの確かめ（TASK-430 の 2/2）

TASK-430 の 1/2 が足したものを引いた出力を置く。時点のコミット（`git rev-parse origin/main`）は `ec8c26b2222427bac06e048fc3e732ca485199a8` で、1/2 の squash と同じ。
private spec 側の記録に従う（ポインタのみ）。

### 宣言の所在

```sh
git grep -n -E 'fn (check_binding_custom_ports|binding_custom_ports_are_[a-z_]+)[<(]' ec8c26b2 -- crates
```

```text
ec8c26b2:crates/contract/src/backend_metal.rs:11829:    fn binding_custom_ports_are_no_api_for_every_capture_and_probe() {
ec8c26b2:crates/contract/src/backend_metal.rs:11847:    fn binding_custom_ports_are_outside_every_table_probe_and_ledger() {
ec8c26b2:crates/contract/tests/backend_metal_capability.rs:196:fn binding_custom_ports_are_no_api_over_the_device() {
ec8c26b2:crates/core/src/capability_rule.rs:387:pub fn check_binding_custom_ports<D: Capabilities + ?Sized>(
```

### 試験の結果

Linux で流した。

```sh
cargo test -p fandhe-silicon-core --features test-support --test capability_binding_custom_ports
```

```text
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
```

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal,test-support --lib binding_custom_port
```

```text
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 778 filtered out; finished in 0.00s
```

### 1/2 の差の範囲

```sh
git diff --name-only ec8c26b2^ ec8c26b2
```

```text
README.md
crates/contract/src/backend_metal.rs
crates/contract/tests/backend_metal_capability.rs
crates/core/src/capability.rs
crates/core/src/capability_rule.rs
crates/core/src/stub_device.rs
crates/core/tests/capability_binding_custom_ports.rs
docs/binding-custom-ports.md
docs/repo-structure/docs-wgsl-graphics-types.md
```

### CI の run

1/2 の squash そのものを対象にした main の push の CI の run `51805184399`。

```sh
gh run view 51805184399 --json conclusion,headSha
```

```text
{"conclusion":"success","headSha":"ec8c26b2222427bac06e048fc3e732ca485199a8"}
```

### 流していない試験

`binding_custom_ports_are_no_api_over_the_device`（`#[ignore]`）は、この節では流していない。

## Vulkan の返し（TASK-440）

`vulkan_capability_of`（`crates/contract/src/backend_vulkan.rs`）が、表と捕捉の値を読まずに 3 鍵へ `NATIVE_PORT_NO_API` を返す。捕捉の失敗・プロファイル・feature によらない。

| 試験 | 確かめる中身 | `#[ignore]` |
| ---- | ------------ | ----------- |
| `binding_custom_ports_are_no_api_for_every_capture` | 捕捉の値のすべてで `NATIVE_PORT_NO_API` を返す | なし |
| `binding_custom_ports_are_outside_every_table` | 機能・表示先・形式の 3 つの表のどこにも無い | なし |
| `binding_custom_ports_are_no_api_over_the_device`（`crates/contract/tests/backend_vulkan_capability.rs`） | 開いた device で同じ値を返し、`check_binding_custom_ports` が `Ok` | あり |

```sh
cargo test -p fandhe-silicon-contract --features backend-vulkan --lib binding_custom_ports
cargo test -p fandhe-silicon-contract --features backend-vulkan,test-support --test backend_vulkan_capability binding_custom_ports -- --ignored
```

## Vulkan の返しの確かめ（TASK-440 の 2/2）

TASK-440 の 1/2 が足したものを引いた出力を置く。時点のコミット（`git rev-parse origin/main`）は `f69dfb60893a6a907293b40092ec7c536813938e` で、1/2 の squash と同じ。
private spec 側の記録に従う（ポインタのみ）。

### 宣言の所在

```sh
git grep -n -E 'fn (check_binding_custom_ports|binding_custom_ports_are_[a-z_]+)[<(]' f69dfb60 -- crates
```

出力のうち `backend_vulkan` と core の行だけを置く。

```text
f69dfb60:crates/contract/src/backend_vulkan.rs:7434:    fn binding_custom_ports_are_no_api_for_every_capture() {
f69dfb60:crates/contract/src/backend_vulkan.rs:7448:    fn binding_custom_ports_are_outside_every_table() {
f69dfb60:crates/contract/tests/backend_vulkan_capability.rs:121:fn binding_custom_ports_are_no_api_over_the_device() {
f69dfb60:crates/core/src/capability_rule.rs:387:pub fn check_binding_custom_ports<D: Capabilities + ?Sized>(
```

### 試験の結果

Linux で流した。

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-vulkan,test-support --lib binding_custom_port
```

```text
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 554 filtered out; finished in 0.00s
```

### 1/2 の差の範囲

```sh
git diff --name-only f69dfb60^ f69dfb60
```

```text
crates/contract/src/backend_vulkan.rs
crates/contract/tests/backend_vulkan_capability.rs
docs/binding-custom-ports.md
```

### CI の run

1/2 の squash を祖先に持つ main の push の CI の run `51912826964`。

```sh
git merge-base --is-ancestor f69dfb60 fba1f342d521166456213f0e6bd7d8a8624eeed7
gh run view 51912826964 --json conclusion,headSha
```

`git merge-base` は終了コード 0。次は `gh run view` の出力。

```text
{"conclusion":"success","headSha":"fba1f342d521166456213f0e6bd7d8a8624eeed7"}
```

### 流していない試験

`binding_custom_ports_are_no_api_over_the_device`（`#[ignore]`）は、この節では流していない。

## CUDA の返しの確かめ（TASK-453 の 2/2）

TASK-453 の 1/2 が足したものを引いた出力を置く。時点のコミット（`git rev-parse origin/main`）は `4db32194310b636e86a2789188f911dedf76979e` で、1/2 の squash と同じ。
private spec 側の記録に従う（ポインタのみ）。

### 宣言の所在

```sh
git grep -n -E 'fn (check_binding_custom_ports|binding_custom_ports_are_[a-z_]+)[<(]' 4db32194 -- crates
```

出力のうち `backend_cuda` と core の行だけを置く。

```text
4db32194:crates/contract/src/backend_cuda.rs:29148:    fn binding_custom_ports_are_no_api_for_every_capture_and_probe() {
4db32194:crates/contract/src/backend_cuda.rs:29172:    fn binding_custom_ports_are_outside_every_table() {
4db32194:crates/contract/tests/backend_cuda_capability.rs:227:fn binding_custom_ports_are_no_api_over_the_device() {
4db32194:crates/core/src/capability_rule.rs:387:pub fn check_binding_custom_ports<D: Capabilities + ?Sized>(
```

### 試験の結果

Linux で流した。

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-cuda,test-support --lib binding_custom_port
```

```text
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 719 filtered out; finished in 0.00s
```

### 1/2 の差の範囲

```sh
git diff --name-only 4db32194^ 4db32194
```

```text
crates/contract/src/backend_cuda.rs
crates/contract/tests/backend_cuda_capability.rs
docs/binding-custom-ports.md
```

### CI の run

1/2 の squash を祖先に持つ main の push の CI の run `51919333457`。

```sh
git merge-base --is-ancestor 4db32194 d92e817d9d274703bd11e9553322cdf2f1daebc5; echo $?
```

```text
0
```

```sh
gh run view 51919333457 --json conclusion,headSha
```

```text
{"conclusion":"success","headSha":"d92e817d9d274703bd11e9553322cdf2f1daebc5"}
```

### 流していない試験

`binding_custom_ports_are_no_api_over_the_device`（`#[ignore]`）は、この節では流していない。
