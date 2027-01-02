# パイプライン生成の入力の種類と受け付けの表（TASK-1706）

入力の種類の型・種類の集合・背後実装ごとの表・表に基づく関門の所在と、本リポの現状の事実を置く頁。
private spec 側の記録に従う（ポインタのみ）。

## 所在

- `crates/core/src/pipeline_input_kind.rs`。公開のパスは `fandhe_silicon_core::pipeline_input_kind`（feature の条件なし）
- `Device::accepted_pipeline_inputs` がこの module の集合を返す。`ComputeOps` はこの module の型を参照しない

## 公開の名前

| 名前 | 内容 |
| ---- | ---- |
| `PipelineInputKind` | `#[non_exhaustive]` の enum。`PipelineInput` の 12 variant と同じ名前・同じ宣言の順 |
| `PipelineInput::kind(&self)` | 入力の種類を返す `const fn`。ソース・語の列・バイト列・入口名は読まない |
| `PipelineInputKinds` | 種類の集合（欄は非公開）。`new`（空）・`with`・`contains`・`is_empty` は `const fn`、`iter` は宣言の順。`Default` は空 |
| `accepted_pipeline_inputs(backend) -> PipelineInputKinds` | 背後実装ごとの表。`const fn` で、失敗しない |
| `__backend_check_pipeline_input(backend, &input)` | `#[doc(hidden)]`。表に基づく関門 |

## 表

| `BackendKind` | 含む種類 |
| ------------- | -------- |
| `Metal` | `Msl`・`Wgsl`・`MslSpecialized`・`MslWithOptions`・`MslSpecializedWithOptions`・`Metallib`（compute の作る操作だけ。描画の入口は `Metallib` を断る） |
| `Cuda` | `CudaC`・`Ptx`・`Wgsl`・`CudaCWithOptions` |
| `Vulkan` | 空 |
| `Dx12Compute` | 空 |
| `Gl` | 空 |

## 関門の返し

| 入力の種類 | 返し |
| ---------- | ---- |
| 表が含む | `Ok(())` |
| 含まない `Wgsl`・`WgslWithOptions` | `Err(ContractError::Unsupported { op: "create_pipeline", backend })`（`backend` は引数の値） |
| 含まないその他 | `Err(ContractError::ArtifactRejected { kind: "unsupported-input", reason })` |

`reason` は `pipeline input <種類> is not accepted by the <背後実装> backend; accepted inputs are <含む種類を宣言の順に ", " でつないだ名前>`。
集合が空のときは `;` の後が `it accepts no inputs`。ソースと入口名は `reason` に載らない。

## 試験の入力と期待

所在は `crates/core/tests/pipeline_input_kind.rs`。期待はリテラルで書く。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 種類は 1 対 1 | 12 入力 → `kind()` が同じ名前の種類。12 個が互いに異なる |
| 集合の基本 | `new()` と `default()` は等しく空。`with` した種類だけ `contains` が真。同じ種類を 2 回足しても 1 件 |
| 列挙の順 | 宣言と逆の順に足す → 宣言の順の 12 件 |
| 表の値 | 5 つの `BackendKind` → 上の表の列と順まで等しい |
| `const` で引ける | `const` の文脈で `accepted_pipeline_inputs` を呼べる |
| 関門と表の一致 | 5 × 12 の 60 組 → 返しの表のとおり。`reason` は全体を比べる |
| 中身を読まない | 目印の語を入れたソース・入口名が `reason` に出ない。空のソース・空の語の列でも、含む種類は `Ok(())` |

## device の問合せ

| 対象 | 値 |
| ---- | -- |
| `Device::accepted_pipeline_inputs(&self) -> PipelineInputKinds` の既定 | `compute()` が `None` なら空。`Some` なら `accepted_pipeline_inputs(backend())`（表の値） |
| `StubDevice` | 種類を照らさないので、`compute()` があれば 12 種の全部、なければ空 |
| `__backend_scoped` の包み | 中の device の値をそのまま返す。`STRICT_WEBGPU_COMPLIANCE` を持たせた包みは、そのうち `Wgsl`・`WgslWithOptions` だけを返す |
| `VulkanDevice` | 上書きし、契約の crate の単体試験のビルドでは `SpirV` だけ、ほかのビルドでは空を返す（`docs/vulkan-create-pipeline.md`） |

中身の検査の成否は含まない。呼び出しの前後で値は変わらない。

`Device::wgsl_language_features` は、この集合に `Wgsl` が在るかで答えを決める（[wgsl-extensions](./wgsl-extensions.md)）。

## device の問合せの試験

所在は `crates/core/tests/pipeline_input_gate.rs`（`test-support` の feature が要る）。試験用の device は、関門を `create_pipeline` の最初に呼び、通ったときだけ下の層の呼び出しを数える。

| 試験 | 入力 → 期待 |
| ---- | ---------- |
| 全入力の一致 | 5 つの `BackendKind` × 12 入力 × `create_pipeline`・`create_pipeline_checked`（120 組）→ 呼ぶ前の `contains` と `is_ok()` が等しい。受け付けで数えが 1 増え、拒否では増えず、拒否の値は返しの表のとおり |
| 拒否の後も使える | 拒否の後に受け付ける種類を渡す → `Ok` |
| 口が無い device | `compute()` が `None` → 5 つの `BackendKind` とも空 |
| 既定の値 | `Metal`・`Cuda` の値が表の列と順まで等しい |
| 問合せは変わらない | 生成の成功と拒否の前後で同じ集合 |
| `StubDevice` | `ComputeOnly`・`Graphics` は 12 種で、12 入力とも `Ok`。`CpuOnly` は空 |
| 包んだ device | `StubDevice` を包む → 中と同じ 12 種。`CpuOnly` は空 |

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --test pipeline_input_kind
cargo test -p fandhe-silicon-core --features test-support --test pipeline_input_gate
cargo test -p fandhe-silicon-core --doc pipeline_input_kind
make public-api-webgpu-check
```

## 完了の条件の確かめ（4/4）

2/4（`8dd4e0839260cf24ec3fe8cea162ef8c5dbaafb5`）と 3/4（`8cd81e54cbd109f597312c270bf26a011c1ec7ba`）が足した型・関数・試験を、base `4ebcee1de0a05aa9f82cdd5276fc1742fb82c0c5` で 1 つずつ引いた出力を置く。

### 型・関数・試験の所在

宣言は `git grep -nE '<パターン>' <base> -- <ファイル>` で引いた。パターンは宣言の種類ごとに変えた。fn・struct・enum は `^ *(pub(\(crate\))? )?(const )?(fn|struct|enum) <名前>\b`、定数は `^ *(pub(\(crate\))? )?const <名前>\b`、`impl` は `^impl .*<名前>`、module は `^pub mod <名前>;`、試験は `^fn <名前>\b`。`crates/core/Cargo.toml` の `[[test]]` の節は `git grep -nE -A1 'name = "<名前>"'` で、名前の行と次の行（`required-features`）を引いた。出力は `パス:行:宣言` の形で、先頭の `<base>:` は落とした。試験の補助の型・関数は載せていない。

2/4 の型・関数・module の宣言。

```text
crates/core/src/pipeline_input_kind.rs:13:pub enum PipelineInputKind {
crates/core/src/pipeline_input_kind.rs:52:    const fn bit(self) -> u32 {
crates/core/src/pipeline_input_kind.rs:67:    pub const fn kind(&self) -> PipelineInputKind {
crates/core/src/pipeline_input_kind.rs:87:pub struct PipelineInputKinds {
crates/core/src/pipeline_input_kind.rs:93:    pub const fn new() -> Self {
crates/core/src/pipeline_input_kind.rs:110:    pub const fn with(self, kind: PipelineInputKind) -> Self {
crates/core/src/pipeline_input_kind.rs:117:    pub const fn contains(self, kind: PipelineInputKind) -> bool {
crates/core/src/pipeline_input_kind.rs:122:    pub const fn is_empty(self) -> bool {
crates/core/src/pipeline_input_kind.rs:127:    pub fn iter(self) -> impl Iterator<Item = PipelineInputKind> {
crates/core/src/pipeline_input_kind.rs:135:    fn default() -> Self {
crates/core/src/pipeline_input_kind.rs:151:pub const fn accepted_pipeline_inputs(backend: BackendKind) -> PipelineInputKinds {
crates/core/src/pipeline_input_kind.rs:172:pub fn __backend_check_pipeline_input(
crates/core/src/pipeline_input_kind.rs:38:    pub(crate) const ALL: [Self; 10] = [
crates/core/src/pipeline_input_kind.rs:134:impl Default for PipelineInputKinds {
crates/core/src/lib.rs:152:pub mod pipeline_input_kind;
```

2/4 の試験（`crates/core/tests/pipeline_input_kind.rs`）。

```text
crates/core/tests/pipeline_input_kind.rs:89:fn kind_is_one_to_one_with_input() {
crates/core/tests/pipeline_input_kind.rs:102:fn set_basics() {
crates/core/tests/pipeline_input_kind.rs:119:fn iteration_follows_declaration_order() {
crates/core/tests/pipeline_input_kind.rs:128:fn table_values() {
crates/core/tests/pipeline_input_kind.rs:147:fn table_is_const() {
crates/core/tests/pipeline_input_kind.rs:165:fn gate_matches_table_for_all_pairs() {
crates/core/tests/pipeline_input_kind.rs:198:fn gate_does_not_read_contents() {
```

3/4 の関数・method・試験の項目。

```text
crates/core/src/pipeline_input_kind.rs:99:    pub(crate) const fn all() -> Self {
crates/core/src/stub_device.rs:1826:const ALL_PIPELINE_INPUT_KINDS: PipelineInputKinds = PipelineInputKinds::all();
crates/contract/src/dispatch_call_probe.rs:338:    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
crates/core/src/device.rs:147:    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
crates/core/src/scoped_device.rs:341:    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
crates/core/src/stub_device.rs:1846:    fn accepted_pipeline_inputs(&self) -> PipelineInputKinds {
crates/core/Cargo.toml:552:name = "pipeline_input_gate"
crates/core/Cargo.toml-553-required-features = ["test-support"]
```

3/4 の試験（`crates/core/tests/pipeline_input_gate.rs`）。

```text
crates/core/tests/pipeline_input_gate.rs:232:fn query_matches_creation_for_every_backend_and_input() {
crates/core/tests/pipeline_input_gate.rs:262:fn creation_works_after_a_rejection() {
crates/core/tests/pipeline_input_gate.rs:272:fn device_without_compute_reports_an_empty_set() {
crates/core/tests/pipeline_input_gate.rs:281:fn default_query_follows_the_table() {
crates/core/tests/pipeline_input_gate.rs:304:fn query_does_not_change_across_creation() {
crates/core/tests/pipeline_input_gate.rs:316:fn stub_device_accepts_every_kind_when_it_has_compute() {
crates/core/tests/pipeline_input_gate.rs:330:fn scoped_device_forwards_the_query() {
```

### `#[ignore]` の数

行頭の属性の行だけを数える。コマンドは `git show <base>:<ファイル> | grep -cE '^[[:space:]]*#\[ignore'`。

| ファイル | 数 |
| -------- | -- |
| `crates/core/src/pipeline_input_kind.rs` | 0 |
| `crates/core/tests/pipeline_input_kind.rs` | 0 |
| `crates/core/tests/pipeline_input_gate.rs` | 0 |

### 依存と unsafe の差

各段の squash そのものの差で測る。依存の差は `git show --format= <sha> -- Cargo.lock deps-approved.toml Cargo.toml | wc -l`、`crates/core/Cargo.toml` の差は `git show --format= <sha> -- crates/core/Cargo.toml | wc -l`、unsafe の差は `git show --format= -U0 <sha> -- crates` の変更行（`---`・`+++` を除く）のうち `unsafe` を含む行の数、`#[ignore]` の増減は `git show --format= -U0 <sha>` の変更行のうち行頭の `#[ignore` の属性の行の数。

| 段 | squash | 依存の差（行） | `crates/core/Cargo.toml` の差（行） | unsafe の差（行） | `#[ignore]` の増減（行） |
| -- | ------ | -------------- | ------------------------------------ | ----------------- | ------------------------ |
| 2/4 | `8dd4e083` | 0 | 0 | 0 | 0 |
| 3/4 | `8cd81e54` | 0 | 15 | 0 | 0 |

3/4 の `crates/core/Cargo.toml` の差は `[[test]]` の項目（`name`・`required-features`）だけで、依存の行は無い。

### CI の run

3/4 のマージ（`8cd81e54cbd109f597312c270bf26a011c1ec7ba`）を祖先に持つ main の push の run は `50085568820`（head は `4ebcee1de0a05aa9f82cdd5276fc1742fb82c0c5`）。
