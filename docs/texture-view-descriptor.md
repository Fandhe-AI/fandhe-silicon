# view の記述子・次元・aspect の型の所在（TASK-1943）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-1943。

## 所在

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/texture/view_desc.rs` |
| 公開のパス | `fandhe_silicon_core::texture::TextureViewDescriptor`・`fandhe_silicon_core::texture::TextureViewDimension`・`fandhe_silicon_core::texture::TextureAspect` |
| feature の条件 | なし |

## 型（2/6）

3 つとも `#[non_exhaustive]`。値だけを扱い、検査・解決の関数は持たない。

| 型 | derive | 値・欄 |
| -- | ------ | ------ |
| `TextureViewDimension` | `Debug`・`Clone`・`Copy`・`PartialEq`・`Eq`・`Hash` | `D1`・`D2`・`D2Array`・`Cube`・`CubeArray`・`D3` |
| `TextureAspect` | 上に `Default` を足したもの | `All`（既定）・`StencilOnly`・`DepthOnly`・`Plane0`・`Plane1`・`Plane2` |
| `TextureViewDescriptor` | `Debug`・`Clone`・`PartialEq`・`Eq`・`Default`（`Copy`・`Hash` は無し） | 下の表 |

`TextureViewDescriptor` の欄と、`new()`（`Default::default()` と同じ値）の値。

| 欄 | 型 | `new()` の値 |
| -- | -- | ------------ |
| `format` | `Option<TextureFormat>` | `None` |
| `dimension` | `Option<TextureViewDimension>` | `None` |
| `usage` | `Option<TextureUsage>` | `None` |
| `aspect` | `TextureAspect` | `All` |
| `base_mip_level` | `u32` | 0 |
| `mip_level_count` | `Option<u32>` | `None` |
| `base_array_layer` | `u32` | 0 |
| `array_layer_count` | `Option<u32>` | `None` |

`new()` と欄への代入は検査しない。

確かめ方:

```text
cargo test -p fandhe-silicon-core --lib texture::view_desc
cargo test -p fandhe-silicon-core --doc TextureViewDescriptor
make doctest-error-code-check
```

## 解決と検査（3/6）

| 項目 | 内容 |
| ---- | ---- |
| 実装 | `crates/core/src/texture/view_check.rs` |
| 公開のパス | `fandhe_silicon_core::texture::resolve_texture_view`・`fandhe_silicon_core::texture::ResolvedTextureView` |
| 引数 | 元のテクスチャの記述子（作成の時に記録した値）・view の記述子・`Capabilities` |
| 返し | `Result<ResolvedTextureView, ContractError>`。欄は非公開で、読み出しは `format()`・`dimension()`・`usage()`・`aspect()`・`base_mip_level()`・`mip_level_count()`・`base_array_layer()`・`array_layer_count()` |

省略した欄は次のとおり埋める。

| 欄 | `None`（省略）のとき |
| -- | -------------------- |
| 形式 | 面に固有の形式。無ければ元の形式 |
| 次元 | 元が `D1` なら `D1`、`D2` で層が 1 なら `D2`、層が 2 以上なら `D2Array`、`D3` なら `D3` |
| 用途 | 元の用途（`Some` の空も同じ） |
| mip の数 | 始まりから末尾まで |
| 層の数 | `D1`・`D2`・`D3` は 1、`Cube` は 6、`D2Array`・`CubeArray` は始まりから末尾まで |

引数の誤りは `InvalidArgument`（文字列は `texture view [規則の名前]:` で始まる）、能力の不足は `CapabilityInsufficient`。
引数の誤りを全部照らしてから能力を照らし、引数の誤りで返すとき `Capabilities` は呼ばない。照らす順は `resolve_texture_view` の `# Errors` にある。
範囲を超える指定は縮めずに拒む。

例:

| 元のテクスチャ | view の指定 | 返し |
| -------------- | ----------- | ---- |
| `D2` 16×16・層 4・mip 5 | 全部省略 | `D2Array`・mip 5 段・層 4 |
| `D2` 16×16・層 1・mip 3 | 始まり 1・mip の数 3 | `InvalidArgument`（`mip_range`） |

確かめ方:

```text
cargo test -p fandhe-silicon-core --lib texture::view_check
cargo test -p fandhe-silicon-core --doc resolve_texture_view
cargo test -p fandhe-silicon-core --doc ResolvedTextureView
make doctest-error-code-check
```

## 既定の解決と引数の拒否の試験（4/6）

置き場は `crates/core/tests/texture_view_check.rs`（feature なし。公開のパスだけを使う外の crate の試験）。能力は試験の中の実装で、問合せを `S2` で返し、描画先と storage の用途の要素も `S2` にする。元のテクスチャ T は `D2` 16×16・層 4・mip 5・`Rgba8Unorm`・`TEXTURE_BINDING | COPY_SRC`。拒否は `ContractError::InvalidArgument` の種類まで照らし、文言は照らさない。

| 試験の名前 | 入力 | 期待 |
| ---------- | ---- | ---- |
| `defaults_are_resolved` | T に全部省略、層 1 の `D2`、`D1`、`D3` 16×16×16 | `D2Array`・mip 0 から 5 段・層 0 から 4 層 / `D2` / `D1` / `D3`（層は 1） |
| `mip_range` | 始まり 2・省略、始まり 4・数 1 / 始まり 5・省略、数 0、(0, 6)、(`u32::MAX`, 1)、(1, `u32::MAX`) | 3 段、1 段 / `InvalidArgument` |
| `d2_array_layer_range` | 始まり 1・省略、始まり 3・数 1、層 1 の元に `D2Array` / 始まり 4・省略、数 0、(1, 4)、(`u32::MAX`, 1)、(1, `u32::MAX`) | 3 層、1 層、1 層 / `InvalidArgument` |
| `d2_single_layer` | T に `D2`・始まり 3 / 始まり 4、数 2 | 層 3 の 1 層 / `InvalidArgument` |
| `cube_layers` | 層 6 / 層 12 の始まり 6 / 層 6 の始まり 1、層 4、数 5、16×8 の層 6 | 6 層 / 層 6 から 6 層 / `InvalidArgument` |
| `cube_array_layers` | 層 12 / 始まり 6 / 始まり 3、始まり 12、数 0、数 7、16×8 の層 12 | 12 層 / 6 層 / `InvalidArgument` |
| `d3_layers` | 始まり 0・数 1 / 始まり 1、数 2 | 1 層 / `InvalidArgument` |
| `dimension_pairs` | 元の 3 次元 × view の 6 次元の 18 組 | 通るのは 6 組、残り 12 組は `InvalidArgument` |
| `multisample_dimensions` | サンプル 4 の `D2` / サンプル 4・層 6 の `Cube`・`CubeArray` | 通る / `InvalidArgument` |
| `usage_subset` | 部分集合、`Some(empty())` / 元に無い用途を含む | その値、元の用途 / `InvalidArgument` |
| `transient_usage` | `TRANSIENT_ATTACHMENT \| RENDER_ATTACHMENT` の元に省略・同じ値 / `RENDER_ATTACHMENT` だけ | 元の用途 / `InvalidArgument` |
| `aspect_formats` | `StencilOnly`・`DepthOnly`・`Plane0`・`Plane1` を面に固有の形式を持つ形式へ省略で / 面を持たない形式、`NV12`・`P010` の `All`・`Plane2`、固有の形式と違う形式の指定 | 固有の形式に解決 / `InvalidArgument` |
| `all_aspect_view_formats` | `view_formats` にある `Rgba8UnormSrgb` / 列が空、列に無い形式 | 通る / `InvalidArgument` |

確かめ方:

```text
cargo test -p fandhe-silicon-core --test texture_view_check
```

## 能力の不足と順の試験（5/6）

置き場は 4/6 と同じ `crates/core/tests/texture_view_check.rs`。能力は試験の中の実装で、形式ごとの描画先・storage の用途の要素と、鍵ごとの段階を差し替え、`query`・`limits`・`texture_format_features` が呼ばれた回数を数える。機能の鍵は `query` で引かれるので、鍵の段階は `query` の値として差し替える。能力の不足は `ContractError::CapabilityInsufficient { feature, required: S2, actual }` の全体を照らす。元のテクスチャは、特に書かない限り 4/6 の T と同じ。

| 試験の名前 | 入力 | 期待 |
| ---------- | ---- | ---- |
| `format_usage_insufficient` | 元が `Rgba8Unorm`・`view_formats` に `Rgba8UnormSrgb`。sRGB の形式だけ storage（または描画先）の要素が `Unsupported`。sRGB の view / 用途を `TEXTURE_BINDING` に絞った同じ view、元の形式のままの view | `feature` が sRGB の形式の鍵・`actual` が `Unsupported` の `CapabilityInsufficient` / 通る / 通る |
| `format_usage_levels` | 描画先・storage それぞれで、要素が `S1`・`Unsupported` / `S2`・`S3` / `capture_failed()` / 要素なし | `actual` が `S1`・`Unsupported` で拒む / 通る / `actual` が `S0` / `actual` が `Unsupported` |
| `render_usage_is_checked_before_storage` | 両方の用途を含む view。描画先 `Unsupported`・storage `S1` / 描画先 `S1`・storage `Unsupported` / 描画先 `S2`・storage `S1` | `actual` が `Unsupported` / `S1` / `S1` |
| `multisample_array_level` | サンプル 4・層 2 の省略（`D2Array`）で `FEATURE_MULTISAMPLE_ARRAY` が `Unsupported`・`S0`・`S1` / `S2` / 鍵が `Unsupported` でサンプル 4 の `D2`、サンプル 1 の `D2Array` | その `actual` で拒む / 通る / 通る |
| `cube_array_level` | 層 12 の `CubeArray` で `DOWNLEVEL_CUBE_ARRAY_TEXTURES` が `Unsupported`・`S0`・`S1` / `S2` / 鍵が `Unsupported` で `Cube` | その `actual` で拒む / 通る / 通る |
| `format_usage_is_checked_before_cube_array` | 形式の用途と立方体の配列の鍵の両方が `Unsupported` | 形式の鍵で拒む |
| `invalid_argument_comes_before_capability` | 形式の用途が足りない device で、mip の範囲も超える / 範囲を正しくする | `InvalidArgument` / `CapabilityInsufficient` |
| `capabilities_are_not_called_on_invalid_argument` | 用途・transient・aspect・形式（`All` と面を指定）・マルチサンプル・次元・層の数・立方体・mip の範囲・層の範囲の各規則に 1 件ずつ当たる入力。device は全部 `Unsupported` | `InvalidArgument` で、能力の呼び出しが 0 回。対照の正しい入力は 1 回以上 |
| `exhaustive_ranges_do_not_panic` | 層 1・4・6・12 と mip 5 の元に、6 次元、mip と層の始まりを `{0, 1, 5, 6, 7, u32::MAX - 1, u32::MAX}`、数を同じ 7 値と省略で振る | panic しない。`Ok` は数が 1 以上で始まり + 数が元の内、始まりと指定した数は指定のまま。`Err` は `InvalidArgument`。同じ入力の 2 回目は同じ値。`D2`・`D2Array`・`Cube`・`CubeArray` で通る組があり、`D1`・`D3` では 0 |

確かめ方:

```text
cargo test -p fandhe-silicon-core --test texture_view_check
```

## 完了の条件の確かめ（6/6）

TASK-1943 の 2/6〜5/6 が足した型・関数・試験を、base `f2b91e754ee5d601f902d5cbad595e2a31cac96b` で 1 つずつ引いた出力と、流したコマンドの結果を置く。記録の正は private spec 側の記録に従う（ポインタのみ）。

### 型・関数・試験の所在

宣言は `git grep -nE '^ *(pub (const )?)?(fn|struct|enum) <名前>\b' <base> -- <ファイル>` で引いた。出力は `パス:行:宣言` の形で、先頭の `<base>:` は落とした。試験の補助の関数と非公開の関数は載せていない。

#### 2/6（`6c06e01c`）

```text
crates/core/src/texture/view_desc.rs:13:pub enum TextureViewDimension {
crates/core/src/texture/view_desc.rs:37:pub enum TextureAspect {
crates/core/src/texture/view_desc.rs:92:pub struct TextureViewDescriptor {
crates/core/src/texture/view_desc.rs:114:    pub const fn new() -> Self {
crates/core/src/texture/view_desc.rs:144:    fn new_fields_are_defaults() {
crates/core/src/texture/view_desc.rs:149:    fn default_fields_are_defaults() {
crates/core/src/texture/view_desc.rs:154:    fn dimension_values_are_distinct() {
crates/core/src/texture/view_desc.rs:165:    fn aspect_values_are_distinct() {
crates/core/src/texture/view_desc.rs:176:    fn aspect_default_is_all() {
```

#### 3/6（`b020d95d`）

```text
crates/core/src/texture/view_check.rs:41:pub struct ResolvedTextureView {
crates/core/src/texture/view_check.rs:55:    pub const fn format(&self) -> TextureFormat {
crates/core/src/texture/view_check.rs:61:    pub const fn dimension(&self) -> TextureViewDimension {
crates/core/src/texture/view_check.rs:67:    pub const fn usage(&self) -> TextureUsage {
crates/core/src/texture/view_check.rs:73:    pub const fn aspect(&self) -> TextureAspect {
crates/core/src/texture/view_check.rs:79:    pub const fn base_mip_level(&self) -> u32 {
crates/core/src/texture/view_check.rs:85:    pub const fn mip_level_count(&self) -> u32 {
crates/core/src/texture/view_check.rs:91:    pub const fn base_array_layer(&self) -> u32 {
crates/core/src/texture/view_check.rs:97:    pub const fn array_layer_count(&self) -> u32 {
crates/core/src/texture/view_check.rs:303:pub fn resolve_texture_view<C: Capabilities + ?Sized>(
crates/core/src/texture/view_check.rs:657:    fn rejects_usage_outside_texture_usage() {
crates/core/src/texture/view_check.rs:664:    fn rejects_partial_usage_of_transient_texture() {
crates/core/src/texture/view_check.rs:680:    fn rejects_aspect_without_format() {
crates/core/src/texture/view_check.rs:687:    fn rejects_all_aspect_format_with_existing_message() {
crates/core/src/texture/view_check.rs:700:    fn rejects_specific_aspect_format_mismatch() {
crates/core/src/texture/view_check.rs:717:    fn rejects_multisample_cube() {
crates/core/src/texture/view_check.rs:734:    fn rejects_dimension_mismatch() {
crates/core/src/texture/view_check.rs:750:    fn rejects_array_layer_count_for_view_dimension() {
crates/core/src/texture/view_check.rs:767:    fn rejects_non_square_cube() {
crates/core/src/texture/view_check.rs:783:    fn rejects_mip_range() {
crates/core/src/texture/view_check.rs:805:    fn rejects_layer_range() {
crates/core/src/texture/view_check.rs:825:    fn resolves_defaults() {
crates/core/src/texture/view_check.rs:842:    fn three_dimensional_depth_is_not_a_layer_count() {
crates/core/src/texture/view_check.rs:859:    fn aspect_format_table_over_all_formats() {
crates/core/src/texture/view_check.rs:907:    fn capability_rows_reject_and_pass() {
```

#### 4/6（`448f0b4a`）

```text
crates/core/tests/texture_view_check.rs:133:fn defaults_are_resolved() {
crates/core/tests/texture_view_check.rs:165:fn mip_range() {
crates/core/tests/texture_view_check.rs:183:fn d2_array_layer_range() {
crates/core/tests/texture_view_check.rs:203:fn d2_single_layer() {
crates/core/tests/texture_view_check.rs:211:fn cube_layers() {
crates/core/tests/texture_view_check.rs:225:fn cube_array_layers() {
crates/core/tests/texture_view_check.rs:240:fn d3_layers() {
crates/core/tests/texture_view_check.rs:249:fn dimension_pairs() {
crates/core/tests/texture_view_check.rs:280:fn multisample_dimensions() {
crates/core/tests/texture_view_check.rs:292:fn usage_subset() {
crates/core/tests/texture_view_check.rs:308:fn transient_usage() {
crates/core/tests/texture_view_check.rs:342:fn aspect_formats() {
crates/core/tests/texture_view_check.rs:388:fn all_aspect_view_formats() {
```

#### 5/6（`46477561`）

```text
crates/core/tests/texture_view_check.rs:538:fn format_usage_insufficient() {
crates/core/tests/texture_view_check.rs:568:fn format_usage_levels() {
crates/core/tests/texture_view_check.rs:612:fn render_usage_is_checked_before_storage() {
crates/core/tests/texture_view_check.rs:637:fn multisample_array_level() {
crates/core/tests/texture_view_check.rs:657:fn cube_array_level() {
crates/core/tests/texture_view_check.rs:674:fn format_usage_is_checked_before_cube_array() {
crates/core/tests/texture_view_check.rs:694:fn invalid_argument_comes_before_capability() {
crates/core/tests/texture_view_check.rs:713:fn capabilities_are_not_called_on_invalid_argument() {
crates/core/tests/texture_view_check.rs:796:fn exhaustive_ranges_do_not_panic() {
```

### 試験の件数

base の作業木で流した結果。

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --lib texture::view_desc` | 5 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --lib texture::view_check` | 15 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test texture_view_check` | 22 | 0 | 0 |

### `#[ignore]` の数

行頭の属性の行だけを数える。コマンドは `git show <base>:<ファイル> | grep -cE '^[[:space:]]*#\[ignore'`。

| ファイル | 数 |
| -------- | -- |
| `crates/core/src/texture/view_desc.rs` | 0 |
| `crates/core/src/texture/view_check.rs` | 0 |
| `crates/core/tests/texture_view_check.rs` | 0 |

### 依存と unsafe の差

各段の squash そのものの差で測る。依存の差は `git show --format= <sha> -- Cargo.lock deps-approved.toml Cargo.toml | wc -l`、`crates/core/Cargo.toml` の差は `git show --format= <sha> -- crates/core/Cargo.toml | wc -l`、unsafe の差は `git show --format= -U0 <sha> -- crates` の変更行（`---`・`+++` を除く）のうち `unsafe` を含む行の数、`#[ignore]` の増減は `git show --format= -U0 <sha>` の変更行のうち行頭の `#[ignore` の属性の行の数。

| 段 | squash | 依存の差（行） | `crates/core/Cargo.toml` の差（行） | unsafe の差（行） | `#[ignore]` の増減（行） |
| -- | ------ | -------------- | ------------------------------------ | ----------------- | ------------------------ |
| 2/6 | `6c06e01c` | 0 | 0 | 0 | 0 |
| 3/6 | `b020d95d` | 0 | 0 | 0 | 0 |
| 4/6 | `448f0b4a` | 0 | 0 | 0 | 0 |
| 5/6 | `46477561` | 0 | 0 | 0 | 0 |

### CI の run

5/6 のマージ（`46477561baf03a95edccf77758a8a00ea4692268`）を祖先に持つ main の push の run は `50007730994`（head は `61c0076798c75d542bdb0ed011b18a76717e6b72`）で、結論は success。
