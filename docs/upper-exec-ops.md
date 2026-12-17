# 上の層の下-2 の窓口の型の所在（TASK-2398）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2398。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 型 | `UpperExec<'d>`（`crates/upper/src/exec_ops.rs`。`lib.rs` から `pub use`）。欄は下-2 の `Exec<'d>` が 1 つだけで、公開の欄は無い |
| 作る関数 | `UpperDevice::exec`・`UpperDevice::exec_with_default`（`crates/upper/src/device.rs`） |
| 読む関数 | `UpperExec::default_opt_in` |
| 操作と問合せ | `UpperExec::query_route`・`f16_fma`・`subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add`・`external_interop_shared_memory`・`hardware_ray_tracing`・`unified_memory_sharing`（`exec_ops.rs`） |
| 試験 | `crates/upper/tests/upper_exec_ops.rs` |
| 試験用の device | `Recorder`（`crates/upper/tests/common/mod.rs`）。`Overrides::query_ex` で能力の問合せの値を、どの鍵にも同じ値で差し替えられる |

## 関数ごとの動き

| 関数 | 動き |
| ---- | ---- |
| `UpperDevice::exec` | `Exec::deny_by_default` で作る。既定の opt-in は `OptIn::default()`（両方偽） |
| `UpperDevice::exec_with_default` | 渡した `OptIn` を既定にして `Exec::new` で作る |
| `UpperExec::default_opt_in` | 作るときに決めた既定を返す。既定を変える関数は無い |
| 操作と問合せの 8 つ | 下-2 の `Exec` の同名の関数を 1 回呼び、引数と結果（`Err` を含む）をそのまま返す。分岐・既定の補い・報告の作り直しは無い |

- 作る関数は呼ぶたびに新しい値を作り、契約の操作を呼ばない。同じ device から既定の違う値を同時に持てる。
- f32 の非正規化数の判定は `Exec` の値ごとに保持されるので、1 つ作って使い回す。
- `UpperDevice` と `Queue` の欄は `&dyn Device` の 1 つのまま。

## 試験

| 試験 | 入力 | 期待 |
| ---- | ---- | ---- |
| `exec_denies_by_default` | `exec()` | `default_opt_in()` が両方偽で、`OptIn::default()` と等しい |
| `exec_with_default_keeps_the_given_value` | 4 通りの `OptIn` で 4 つの値を同時に持つ | 全部作った後に読んでも、それぞれ渡した値と等しい |
| `cpu_route_operations_write_the_expected_values` | 上書き「CPU だけ」で `f16_fma`・`subgroup_sum_u32`・`subgroup_sum_f32`・`atomic_add` を host の小さい列で呼ぶ | 4 つとも `Outcome::Ran`（`Route::Cpu`）で、出力がリテラルの期待と一致 |
| `creating_exec_calls_no_contract_operation` | `exec()` と `exec_with_default` の 4 通りを作って `default_opt_in()` を読む | `Recorder` の呼び出しの記録が空 |
| `constant_unavailable_operations_report_no_route` | 4 通りの `OptIn` で定数の 3 入口を呼ぶ | 3 つとも `Unavailable`（経路なし）で、`query_route` の報告と等しい |
| `query_route_matches_the_cpu_route_of_an_operation` | 上書き「CPU だけ」で `subgroup_sum_u32` の `query_route` | 経路が `Route::Cpu` |
| `operation_errors_pass_through_unchanged` | 長さの合わない列で `f16_fma` を呼ぶ | `Err` がそのまま返る |
| `default_exec_denies_fallback_without_override` | 非対応の device で `exec()` と上書きなしの 4 操作 | 4 つとも `Unavailable`（経路なし・`OptInNotGiven`）で、出力は変わらず、`submit` の記録が無い |
| `deny_override_never_runs_a_fallback` | 非対応の device で既定 4 通りに上書き（両方偽）の 4 操作 | 4 つとも `Unavailable` で、出力は変わらない |
| `opt_in_results_match_direct_exec` | 既定 4 通り × 上書き 5 通り × 能力 3 通り × 4 操作を、窓口と `Exec::new` の直接で呼ぶ | 結果・出力・呼び出しの記録が等しく、記録は能力の問合せ 1 回。結果の内訳は `Unavailable` 40・`Ran` 40・`Err` 160 |
| `override_applies_to_one_call_only` | 既定が両方偽で、上書きなし・CPU だけ・上書きなしの順に呼ぶ | `Unavailable`・`Ran`・`Unavailable`。各回の後も `default_opt_in()` は同じ |
| `deny_override_wins_over_permissive_default` | 既定が CPU だけで、上書き（両方偽）の次に上書きなし | `Unavailable`、次は `Ran` |
| `query_route_reports_match_direct_exec` | 既定 4 通り × 上書き 5 通り × 能力 3 通り × 4 操作の `query_route` を、窓口と `Exec::new` の直接で呼ぶ | 報告（`Err` を含む）と呼び出しの記録が等しく、記録は能力の問合せ 1 回。経路の内訳は、なし・`Native`・`GpuEmulated`・`Cpu` が各 40、`Err` が 80 |
| `query_route_reports_gpu_emulated_for_f16_fma` | 非対応の device で、上書き「GPU だけ」の `f16_fma` の `query_route` | 経路が `GpuEmulated`、`native_reason` が `CapabilityUnsupported(Some(NotSupported))`、`fallback_reason` と `f32_denormal` が無く、`observed_level` が `Unsupported` |
| `native_reason_and_observed_level_pass_through` | 非対応（理由 4 通り）と段階 S0・S1 で、上書き（両方偽）と「CPU だけ」の 4 操作を `query_route` と入口で呼ぶ | 両方の報告で、`native_reason` は非対応なら渡した理由、S0・S1 なら `CapabilityUnknown`。`observed_level` は差し替えた段階のままで、経路は `None` と `Cpu` |
| `operation_reports_match_query_route` | 既定 4 通り × 上書き 5 通り × 能力 3 通り × 4 操作を、同じ窓口の `query_route`、入口の順に呼ぶ | 入口が `Ok` の組は報告が `query_route` の報告と等しく、`Ran` は経路あり、`Unavailable` は経路なし。件数は一致 80・`Err` 160 |
| `zero_elements_error_matches_direct_exec` | 要素数 0 で、既定 4 通り × 上書き 5 通り × 4 操作を呼ぶ | `Err(InvalidArgument(_))` で直接と等しく、出力は変わらず、呼び出しの記録が空 |
| `gpu_only_error_matches_direct_exec` | 非対応の device で、上書き「GPU だけ」の 4 操作 | 操作名と `Metal` を持つ `Err(Unsupported { .. })` で直接と等しく、出力は変わらない |
| `constant_unavailable_operations_ignore_opt_in_and_capability` | 既定 4 通り × 上書き 5 通り × 能力（非対応・S2）で定数の 3 入口を呼ぶ | 3 つとも `Unavailable`（経路なし）で、`native_reason` と `fallback_reason` が `SemanticsNotPreservable`、`observed_level` が無く、呼び出しの記録が空 |

## 確かめ方

```text
cargo test -p fandhe-silicon-upper --test upper_exec_ops
make upper-source-check
make upper-layer-check
```

## 完了の条件の確かめ

PR #22411・#22415・#22422・#22428 が足した名前の所在、試験の件数、`#[ignore` の数、依存と `unsafe` の差、検査の出力、CI の run を、コマンドと出力だけで残す。測った main は `2782d7bbd2afc06a544b42548eacd42a29c425ab`。

| 段 | PR | squash |
| -- | -- | ------ |
| 2/6 | #22411 | `2177f8d6c8f06811a151d8e2728a2442ef514b74` |
| 3/6 | #22415 | `f77822c31ac7b2a9c098b52a1ca41568684c8392` |
| 4/6 | #22422 | `979a0e7808a335eaa2e2cefb99bea4a96640e584` |
| 5/6 | #22428 | `891cd08eb1553b60601e4b1e18f271bc29ffe8ab` |

### 足した型・関数の所在

```text
$ git grep -n -E '^ *(pub(\(crate\))? )?(fn|struct) (UpperExec|from_exec|default_opt_in|query_route|f16_fma|subgroup_sum_u32|subgroup_sum_f32|atomic_add|external_interop_shared_memory|hardware_ray_tracing|unified_memory_sharing|exec|exec_with_default)\b' -- crates/upper/src
crates/upper/src/device.rs:46:    pub fn exec(&self) -> UpperExec<'d> {
crates/upper/src/device.rs:51:    pub fn exec_with_default(&self, default_opt_in: OptIn) -> UpperExec<'d> {
crates/upper/src/exec_ops.rs:24:pub struct UpperExec<'d> {
crates/upper/src/exec_ops.rs:30:    pub(crate) fn from_exec(inner: Exec<'d>) -> Self {
crates/upper/src/exec_ops.rs:35:    pub fn default_opt_in(&self) -> OptIn {
crates/upper/src/exec_ops.rs:40:    pub fn query_route(
crates/upper/src/exec_ops.rs:49:    pub fn f16_fma(
crates/upper/src/exec_ops.rs:59:    pub fn subgroup_sum_u32(
crates/upper/src/exec_ops.rs:69:    pub fn subgroup_sum_f32(
crates/upper/src/exec_ops.rs:79:    pub fn atomic_add(
crates/upper/src/exec_ops.rs:90:    pub fn external_interop_shared_memory(
crates/upper/src/exec_ops.rs:98:    pub fn hardware_ray_tracing(&self, opt_in: Option<OptIn>) -> Result<Outcome, ContractError> {
crates/upper/src/exec_ops.rs:103:    pub fn unified_memory_sharing(&self, opt_in: Option<OptIn>) -> Result<Outcome, ContractError> {
$ git grep -n -E 'mod exec_ops|pub use exec_ops' -- crates/upper/src/lib.rs
crates/upper/src/lib.rs:27:mod exec_ops;
crates/upper/src/lib.rs:29:pub use exec_ops::UpperExec;
$ git grep -n 'query_ex: Option' -- crates/upper/tests/common/mod.rs
crates/upper/tests/common/mod.rs:81:    pub query_ex: Option<CapabilityQuery>,
```

### 足した試験の所在（2/6）

```text
$ git grep -n -E 'fn (exec_denies_by_default|exec_with_default_keeps_the_given_value|creating_exec_calls_no_contract_operation)\(' -- crates/upper/tests/upper_exec_ops.rs
crates/upper/tests/upper_exec_ops.rs:32:fn exec_denies_by_default() {
crates/upper/tests/upper_exec_ops.rs:46:fn exec_with_default_keeps_the_given_value() {
crates/upper/tests/upper_exec_ops.rs:59:fn creating_exec_calls_no_contract_operation() {
```

### 足した試験の所在（3/6）

```text
$ git grep -n -E 'fn (cpu_route_operations_write_the_expected_values|constant_unavailable_operations_report_no_route|query_route_matches_the_cpu_route_of_an_operation|operation_errors_pass_through_unchanged)\(' -- crates/upper/tests/upper_exec_ops.rs
crates/upper/tests/upper_exec_ops.rs:83:fn cpu_route_operations_write_the_expected_values() {
crates/upper/tests/upper_exec_ops.rs:141:fn constant_unavailable_operations_report_no_route() {
crates/upper/tests/upper_exec_ops.rs:168:fn query_route_matches_the_cpu_route_of_an_operation() {
crates/upper/tests/upper_exec_ops.rs:179:fn operation_errors_pass_through_unchanged() {
```

### 足した試験の所在（4/6）

```text
$ git grep -n -E 'fn (default_exec_denies_fallback_without_override|deny_override_never_runs_a_fallback|opt_in_results_match_direct_exec|override_applies_to_one_call_only|deny_override_wins_over_permissive_default)\(' -- crates/upper/tests/upper_exec_ops.rs
crates/upper/tests/upper_exec_ops.rs:380:fn default_exec_denies_fallback_without_override() {
crates/upper/tests/upper_exec_ops.rs:396:fn deny_override_never_runs_a_fallback() {
crates/upper/tests/upper_exec_ops.rs:411:fn opt_in_results_match_direct_exec() {
crates/upper/tests/upper_exec_ops.rs:449:fn override_applies_to_one_call_only() {
crates/upper/tests/upper_exec_ops.rs:472:fn deny_override_wins_over_permissive_default() {
```

### 足した試験の所在（5/6）

```text
$ git grep -n -E 'fn (query_route_reports_match_direct_exec|query_route_reports_gpu_emulated_for_f16_fma|native_reason_and_observed_level_pass_through|operation_reports_match_query_route|zero_elements_error_matches_direct_exec|gpu_only_error_matches_direct_exec|constant_unavailable_operations_ignore_opt_in_and_capability)\(' -- crates/upper/tests/upper_exec_ops.rs
crates/upper/tests/upper_exec_ops.rs:488:fn query_route_reports_match_direct_exec() {
crates/upper/tests/upper_exec_ops.rs:530:fn query_route_reports_gpu_emulated_for_f16_fma() {
crates/upper/tests/upper_exec_ops.rs:551:fn native_reason_and_observed_level_pass_through() {
crates/upper/tests/upper_exec_ops.rs:619:fn operation_reports_match_query_route() {
crates/upper/tests/upper_exec_ops.rs:655:fn zero_elements_error_matches_direct_exec() {
crates/upper/tests/upper_exec_ops.rs:683:fn gpu_only_error_matches_direct_exec() {
crates/upper/tests/upper_exec_ops.rs:708:fn constant_unavailable_operations_ignore_opt_in_and_capability() {
```

試験の補助（`run_op`・`Caller`・`sentinel` など）は載せていない。

### `cargo test -p fandhe-silicon-upper --locked --test upper_exec_ops` の件数

| 終了コード | passed | failed | ignored |
| ---------- | ------ | ------ | ------- |
| 0 | 19 | 0 | 0 |

### `#[ignore` の数（行頭の属性の行）

```text
$ git grep -h '^ *#\[ignore' -- crates/upper | wc -l
0
```

### 依存と `unsafe` の差（各 squash そのものの差）

どの squash も、依存のファイルの差の行数・`//!` の行を除いた `unsafe` を含む行の差の数・`#[ignore` の行の差の数は 0。`unsafe` の数は `//!` の行を除いたもの。

```text
$ git diff --stat <squash>^..<squash> -- Cargo.toml Cargo.lock deps-approved.toml crates/upper/Cargo.toml | wc -l
0
$ git diff -U0 <squash>^..<squash> -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -v '^[-+]//!' | grep -c unsafe
0
$ git diff -U0 <squash>^..<squash> | grep -c '^[-+] *#\[ignore'
0
```

### `make upper-source-check`・`make upper-layer-check`

```text
$ make upper-source-check
record: commit=2782d7bbd2af rs_files=8 build_rs=no global_state=0 env_fs=0 table_fns=7 contract_ops=14 contract_calls=3 contract_call_mismatch=0 dispatch_ex=0 failure_constructs=0
ok: upper source scan passed
$ make upper-layer-check
record: commit=2782d7bbd2afc06a544b42548eacd42a29c425ab rs_files=16 direct_deps=3 forbid=yes unsafe_total=0 chip_deps=0 chip_paths=0 other_deps=0 measure_pkgs=7 measure_contract_pkgs=3 measure_forbidden=0
ok: 16 .rs file(s) and 3 direct dependenc(ies) checked, forbid(unsafe_code) declared, unsafe=0 chip_deps=0 chip_paths=0 other_deps=0 measure_contract_dependents=3 forbidden_features=0
```

### CI の run

PR #22428 を祖先に持つ main の push の run。

```text
$ gh run view 50129591841 --json headSha,conclusion,workflowName
{"conclusion":"success","headSha":"489676e8b521bc770ccb7e37da9549d2655cc054","workflowName":"CI"}
$ git merge-base --is-ancestor 891cd08eb1553b60601e4b1e18f271bc29ffe8ab 489676e8b521bc770ccb7e37da9549d2655cc054 && echo ancestor
ancestor
```
