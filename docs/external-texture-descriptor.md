# 外部テクスチャの記述子の型と検査の所在（TASK-1946）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1946。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/texture/external.rs`（型）・`crates/core/src/texture/external_check.rs`（検査） |
| 公開のパス | `fandhe_silicon_core::texture::{ExternalTextureFormat, ExternalTextureTransferFunction, ExternalTextureDescriptor, validate_external_texture_descriptor}` |
| feature の条件 | なし |

## 型と検査（2/4）

| 型 | 内容 |
| -- | ---- |
| `ExternalTextureFormat` | `Rgba`・`Nv12`・`Yu12`（`#[non_exhaustive]`）。`plane_count()` は 1・2・3 |
| `ExternalTextureTransferFunction` | 公開の `a`・`b`・`g`・`k`（`f32`）。`Default` は 4 つとも 1.0 |
| `ExternalTextureDescriptor<'a>` | `#[non_exhaustive]`。`new(format)` で作り欄を書き換える |

`ExternalTextureDescriptor` の欄: `label`（`Option<&str>`）・`width`・`height`・`format`・`yuv_conversion_matrix`（4x4）・`gamut_conversion_matrix`（3x3）・`src_transfer_function`・`dst_transfer_function`・`sample_transform`（3x2）・`load_transform`（3x2）。行列は列優先の `f32`。

`new(format)` の値は、ラベルなし・幅と高さ 0・行列は全部恒等・転送関数は 2 つとも既定。`new` と欄への代入は検査しない。

`validate_external_texture_descriptor(desc, plane_count)` は、上から照らして最初に当たった 1 件を `InvalidArgument` で返す。ラベルは読まない。

| 順 | 場合 | 文字列 |
| -- | ---- | ------ |
| 1 | `yuv_conversion_matrix` に非有限（`Rgba` では照らさない） | `external texture yuv_conversion_matrix must be finite` |
| 2 | `gamut_conversion_matrix` に非有限 | `external texture gamut_conversion_matrix must be finite` |
| 3 | `src_transfer_function` に非有限 | `external texture src_transfer_function must be finite` |
| 4 | `dst_transfer_function` に非有限 | `external texture dst_transfer_function must be finite` |
| 5 | `sample_transform` に非有限 | `external texture sample_transform must be finite` |
| 6 | `load_transform` に非有限 | `external texture load_transform must be finite` |
| 7 | 幅と高さの片方だけが 0 | `external texture width and height must be both zero or both non-zero` |
| 8 | 平面の数が `format.plane_count()` と違う | `external texture format needs {expected} planes, got {actual}` |

確かめ方:

```text
cargo test -p fandhe-silicon-core --lib texture::external
cargo test -p fandhe-silicon-core --doc texture::external
make doctest-error-code-check
```

## 外の crate からの試験（3/4）

置き場は `crates/core/tests/external_texture_descriptor.rs`（feature なし。公開のパスだけを使う外の crate の試験）。拒否は `ContractError::InvalidArgument` の種類と、文字列に当たった欄の名前が入ることを照らす。

| 試験の名前 | 入力 | 期待 |
| ---------- | ---- | ---- |
| `rgba_needs_one_plane` | `Rgba` に平面の数 1 / 0・2・3 | 通る / `InvalidArgument` |
| `nv12_needs_two_planes` | `Nv12` に 2 / 0・1・3 | 通る / `InvalidArgument` |
| `yu12_needs_three_planes` | `Yu12` に 3 / 0・1・2・4 | 通る / `InvalidArgument` |
| `transfer_function_default_is_identity` | `Default` と、3 つの形式の `new` | 母数が 4 つとも 1.0 |
| `transfer_function_rejects_non_finite` | 2 つの転送関数の 4 つの母数に NaN・正負の無限（24 組）/ 0.0・-1.0 | `InvalidArgument` / 通る |
| `transforms_and_matrices_reject_non_finite` | `Nv12` の 4 つの行列の全要素に NaN・正の無限を 1 つずつ（74 組）/ 回転と反転の有限の行列 | `InvalidArgument` / 通る |
| `rgba_ignores_the_yuv_matrix` | `yuv_conversion_matrix` だけが NaN の `Rgba` / `Nv12`・`Yu12` | 通る / `InvalidArgument` |
| `size_is_both_zero_or_both_non_zero` | (0, 0)・(1, 1)・(`u32::MAX`, `u32::MAX`) / (0, 1)・(1, 0) | 通る / `InvalidArgument` |
| `first_failure_is_returned_in_order` | 8 つの違反を入れた `Nv12` から、先の違反を 1 つずつ直す | 返る文字列が上の表の順に変わり、全部直すと通る。検査の前後で記述子の `Debug` の文字列が同じ |
| `label_is_not_read` | ラベルが空・内側に NUL・65,536 バイト | ラベルなしと同じ結果 |

確かめ方:

```text
cargo test -p fandhe-silicon-core --test external_texture_descriptor
```

## 完了の条件の確かめ（4/4）

TASK-1946 の 2/4（`3f546786`）と 3/4（`539cdaa7`）が足した型・関数・試験を、base `8e7fb7e1ad941a3c59e39cdba35a73ec7c8226e7` で 1 つずつ引いた出力を置く。

### 型・関数・試験の所在

宣言は `git grep -nE '^ *(pub )?(const )?(fn|struct|enum) <名前>\b' <base> -- <ファイル>` で引いた。`Default` の実装は `git grep -n '^impl Default for ExternalTextureTransferFunction' <base> -- crates/core/src/texture/external.rs`、module の宣言は `git grep -nE '(mod|use) external' <base> -- crates/core/src/texture.rs` で引いた。出力は `パス:行:宣言` の形で、先頭の `<base>:` は落とした。試験の補助の関数は載せていない。

```text
crates/core/src/texture.rs:510:mod external;
crates/core/src/texture.rs:511:pub use external::{
crates/core/src/texture.rs:515:mod external_check;
crates/core/src/texture.rs:516:pub use external_check::validate_external_texture_descriptor;
crates/core/src/texture/external.rs:31:pub enum ExternalTextureFormat {
crates/core/src/texture/external.rs:43:    pub const fn plane_count(self) -> usize {
crates/core/src/texture/external.rs:56:pub struct ExternalTextureTransferFunction {
crates/core/src/texture/external.rs:67:impl Default for ExternalTextureTransferFunction {
crates/core/src/texture/external.rs:117:pub struct ExternalTextureDescriptor<'a> {
crates/core/src/texture/external.rs:144:    pub fn new(format: ExternalTextureFormat) -> Self {
crates/core/src/texture/external_check.rs:42:pub fn validate_external_texture_descriptor(
```

```text
crates/core/src/texture/external_check.rs:90:    fn new_descriptor_passes_with_own_plane_count() {
crates/core/src/texture/external_check.rs:101:    fn each_failure_returns_its_exact_message() {
crates/core/tests/external_texture_descriptor.rs:46:fn rgba_needs_one_plane() {
crates/core/tests/external_texture_descriptor.rs:56:fn nv12_needs_two_planes() {
crates/core/tests/external_texture_descriptor.rs:66:fn yu12_needs_three_planes() {
crates/core/tests/external_texture_descriptor.rs:76:fn transfer_function_default_is_identity() {
crates/core/tests/external_texture_descriptor.rs:93:fn transfer_function_rejects_non_finite() {
crates/core/tests/external_texture_descriptor.rs:136:fn transforms_and_matrices_reject_non_finite() {
crates/core/tests/external_texture_descriptor.rs:175:fn rgba_ignores_the_yuv_matrix() {
crates/core/tests/external_texture_descriptor.rs:188:fn size_is_both_zero_or_both_non_zero() {
crates/core/tests/external_texture_descriptor.rs:204:fn first_failure_is_returned_in_order() {
crates/core/tests/external_texture_descriptor.rs:246:fn label_is_not_read() {
```

### 試験の件数

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --test external_texture_descriptor` | 10 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --lib texture::external` | 2 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc texture::external` | 5（実行 3・`compile_fail` 2） | 0 | 0 |

### 公開 API の検査

`make public-api-check` の最後の行: `ok: 10 public API document(s) checked, no wgpu-family references`

### `#[ignore]` の数

行頭の属性の行だけを数える。コマンドは `git show <base>:<ファイル> | grep -cE '^[[:space:]]*#\[ignore'`。

| ファイル | 数 |
| -------- | -- |
| `crates/core/src/texture/external.rs` | 0 |
| `crates/core/src/texture/external_check.rs` | 0 |
| `crates/core/tests/external_texture_descriptor.rs` | 0 |

### 依存と unsafe の差

2/4・3/4 の squash そのものの差で測る。依存の差は `git show --format= <sha> -- Cargo.lock deps-approved.toml Cargo.toml | wc -l`、`crates/core/Cargo.toml` の差は `git show --format= <sha> -- crates/core/Cargo.toml | wc -l`、unsafe の差は `git show --format= -U0 <sha> -- crates` の変更行（`---`・`+++` を除く）のうち `unsafe` を含む行の数、`#[ignore]` の増減は `git show --format= -U0 <sha>` の変更行のうち行頭の `#[ignore` の属性の行の数。

| 段 | squash | 依存の差（行） | `crates/core/Cargo.toml` の差（行） | unsafe の差（行） | `#[ignore]` の増減（行） |
| -- | ------ | -------------- | ------------------------------------ | ----------------- | ------------------------ |
| 2/4 | `3f546786` | 0 | 0 | 0 | 0 |
| 3/4 | `539cdaa7` | 0 | 0 | 0 | 0 |

### CI の run

3/4 のマージ（`539cdaa76e7862e8e5cacc4d6357baaa1d2319bd`）を祖先に持つ main の push の run は `50609595010`（head は `539cdaa76e7862e8e5cacc4d6357baaa1d2319bd`、conclusion は success）。

## 外部テクスチャの型と、作る・破棄する操作（TASK-373）

### 所在

| 項目 | 内容 |
| ---- | ---- |
| 型 | `crates/core/src/texture/external_handle.rs` の `ExternalTexture<'v>`。平面の view を借用する。公開の欄・`Clone`・`Copy`・`Drop` は無い |
| 平面の照合 | `crates/core/src/texture/external_plane_check.rs` の `ExternalTexturePlane`・`validate_external_texture_planes` |
| 操作 | `crates/core/src/texture/ops.rs` の `TextureOps::create_external_texture`・`destroy_external_texture`。どちらも既定の本体は無い |
| 公開のパス | `fandhe_silicon_core::texture::…`（feature の条件なし） |

### 平面の照合の順

最初に平面の数を `format.plane_count()` と照らし、続けて平面を先頭から次の順に照らす。最初に当たった 1 件を `InvalidArgument` で返す。

1. サンプル数が 1
2. view の次元が `D2`
3. 浮動小数の形式で、`Filterable` が段階 `S2` を満たす
4. 成分の数が合う（`Rgba` は 4、`Nv12` は 1 と 2、`Yu12` はどれも 1）
5. view の用途に `TEXTURE_BINDING` がある

### 試験用の device

作成は次の順に照らし、作成時の記録で判定する。断ったときは番号を進めず、表も変えない。

| 順 | 場合 | 返す値 |
| -- | ---- | ------ |
| 1 | 平面の view か元のテクスチャが別の device | `DeviceMismatch` |
| 2 | view か元のテクスチャが表に無い・世代違い・元の識別子の違い | `InvalidArgument` |
| 3 | 記述子の値（上の「型と検査」の順） | `InvalidArgument` |
| 4 | 平面の照合 | `InvalidArgument` |
| 5 | 番号が尽きた | `BackendFailure { op: "create_external_texture", .. }` |

形式の能力は固定の値（`Filterable` が `S2`）を使う。破棄は外部テクスチャの項目だけを除き、平面の view と元のテクスチャは残る。作って落としただけの項目は、元のテクスチャの破棄で除く。

### 背後実装と包み

| 対象 | 作成 | 破棄 |
| ---- | ---- | ---- |
| Metal・Vulkan・CUDA | 引数を読まずに `Unsupported { op: "create_external_texture", .. }` | 何もしない |
| `ScopedDevice` | 中の device へ 1 回渡し、記録に `textures.create_external_texture`（欄は `planes`・`width`・`height` と、成功のときの `id`）を書く。`STRICT_WEBGPU_COMPLIANCE` があれば中の作成を呼ばずに `Unsupported` | 中の device へ渡し、記録に `textures.destroy_external_texture`（欄は `external_texture`）を書く |

### 確かめ方

```text
cargo test -p fandhe-silicon-core --lib texture::external
cargo test -p fandhe-silicon-core --lib --features test-support stub_device
cargo test -p fandhe-silicon-core --features test-support --test texture_external
cargo test -p fandhe-silicon-core --all-features --doc texture
```
