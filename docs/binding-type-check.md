# 束縛の種類の型（TASK-1999）の所在と本リポの現状

束縛の種類の型の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
対応づけは TASK-1999 のポインタだけにする。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1999。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 束縛の種類の型

すべて `crates/core/src/binding.rs`（`fandhe_silicon_core::binding`。feature の条件なし）。

| 名前 | 内容 |
| ---- | ---- |
| `BindingType` | `Buffer`・`Sampler { ty }`・`Texture { sample_type, view_dimension, multisampled }`・`StorageTexture { access, format, view_dimension }`・`AccelerationStructure { vertex_return }`・`ExternalTexture` の 6 種。変種も `#[non_exhaustive]` |
| `SamplerBindingType` | `Filtering`・`NonFiltering`・`Comparison`（`#[non_exhaustive]`） |
| `TextureSampleType` | `Float { filterable }`・`Depth`・`Sint`・`Uint`（`#[non_exhaustive]`） |

- 組み立ては `BindingType::sampler`・`texture`・`storage_texture`・`acceleration_structure`・`external_texture`（どれも `const fn` で、検査をしない）
- 外の crate の `match` の腕は `BindingType::ExternalTexture { .. }` と書く

## 対応するテスト

| 確かめること | テスト |
| ------------ | ------ |
| 5 種の組み立て関数の生成・照合・等価性 | `crates/core/tests/binding_types.rs` の `rest_binding_type_constructors_build_matching_variants` |
| 3 つの列挙が `#[non_exhaustive]` のまま | `crates/core/tests/binding_non_exhaustive.rs`、rustdoc の `compile_fail,E0004`・`compile_fail,E0639` |

## 確かめ方

```text
cargo test -p fandhe-silicon-core --test binding_non_exhaustive
cargo test -p fandhe-silicon-core --doc binding
make doctest-error-code-check
```

## 束縛の種類ごとの検査の関数

置き場は `crates/core/src/binding/type_check.rs`、公開のパスは `fandhe_silicon_core::binding`（feature の条件なし）。
どれも状態を持たない純粋関数で、照らす順に最初に当たった 1 件を返す（TASK-1999）。

| 関数 | 返す値の種類 |
| ---- | ------------ |
| `check_binding_type` | `InvalidArgument`。能力は問い合わせない |
| `check_acceleration_structure_capability` | `CapabilityInsufficient` |
| `check_external_texture_capability` | `CapabilityInsufficient` |
| `check_sampler_binding` | `InvalidArgument` |
| `check_texture_binding` | `InvalidArgument` |
| `check_storage_texture_binding` | `InvalidArgument` |
| `check_external_texture_view` | `InvalidArgument` |
| `check_sampling_pair` | `InvalidArgument` |

- `check_binding_type` は storage のアクセスと形式の能力、加速構造・外部テクスチャの機能を照らさない。
- `check_texture_binding` の `features` は view の形式の値、`sample_count` は元のテクスチャの値を呼び手が渡す。
- 照らす順と拒否の条件は、各関数の rustdoc の `# Errors` 節にある。各条件と順序は `crates/core/src/binding/type_check.rs` の単体試験（`*_rejections_follow_the_documented_order`）が確かめる。

```text
cargo test -p fandhe-silicon-core --lib binding::type_check
cargo test -p fandhe-silicon-core --doc binding
```

## 外の crate からの試験

`crates/core/tests/binding_type_check.rs` に置く。公開のパスだけを使い、期待は文字列と値のリテラルで書く（TASK-1999）。確かめ方は次のとおり。

```text
cargo test -p fandhe-silicon-core --test binding_type_check
```

| 試験 | 確かめること |
| ---- | ------------ |
| `constructors_keep_the_fields` | 組み立ての関数が、渡した値の欄を持つ |
| `multisampled_textures_are_two_dimensional_and_unfilterable` | 6 次元 × `multisampled` × 標本の型。次元の規則がフィルタの規則より先 |
| `storage_textures_reject_cube_views` | 6 次元 × 4 アクセス。`Cube`・`CubeArray` だけ拒む |
| `buffer_sampler_and_external_declarations_pass` | 残りの種類の宣言は通る |
| `acceleration_structure_needs_its_features` | 頂点の返却の有無で問う鍵の列、足りないときの 3 欄 |
| `external_texture_needs_its_feature` | 同じ形で、外部テクスチャの鍵を問う |
| `sampler_filters_follow_the_declaration` | 3 つのフィルタの 8 組 × 3 値 |
| `sampler_comparison_follows_the_declaration` | 比較関数の有無 × 3 値。フィルタの規則が先 |
| `float_declarations_follow_filterability` | `Filterable` の段階と浮動小数・深度・整数の受け入れ |
| `depth_and_integer_declarations` | 深度・符号つき・符号なし整数と、面の指定の扱い |
| `texture_samples_and_dimension_must_match` | 標本の数・種別・次元の順の拒否 |
| `storage_view_must_match` | 次元・形式（sRGB の対を含む）・mip の段の数 |
| `external_texture_view_limits` | 受ける 3 形式と 5 つの規則の順 |
| `sampling_pairs` | サンプラー 3 種 × テクスチャの種類の組 |

能力の値は 2 種の試験用の実装で与える。値を作る側は問合せに常に `S2` を返し、数える側は問合せられた鍵を順に記録する。

## 完了の条件の確かめ

下の値は `8b83b282d6be35dde4ff021c89f99de4668b67e5`（origin/main）で取った出力。private spec 側の記録に従う（ポインタのみ）。

### 所在

TASK-1999 の各段の squash は次のとおり。

| 段 | squash | PR |
| -- | ------ | -- |
| 2/6 | `a93b2cd5` | #22637 |
| 3/6 | `ed5c14ed` | #22649 |
| 4/6 | `4cc0e839` | #22656 |

名前は各 squash の差分の `+` 行から取り、次の式で引いた。

```text
git grep -nE '^ *pub (const )?(fn|enum|struct) <名前>\b' <base> -- <ファイル>
git grep -nE '^ *(#\[non_exhaustive\] *)?<変種>\b' <base> -- crates/core/src/binding.rs
```

| 名前 | ファイル | 引いた数 |
| ---- | -------- | -------- |
| `BindingType` の変種 `Sampler`・`Texture`・`StorageTexture`・`AccelerationStructure`・`ExternalTexture` | `crates/core/src/binding.rs` | 5 |
| 組み立ての関数 `sampler`・`texture`・`storage_texture`・`acceleration_structure`・`external_texture` | `crates/core/src/binding.rs` | 5 |
| 列挙 `SamplerBindingType`・`TextureSampleType` | `crates/core/src/binding.rs` | 2 |
| 検査の関数 `check_binding_type` など 8 つ（`pub fn`） | `crates/core/src/binding/type_check.rs` | 8 |

### 件数

| 数えたもの | コマンドの形 | ファイルごとの件数 |
| ---------- | ------------ | ------------------ |
| `#[test]` | `git grep -c '#\[test\]' <base> -- <ファイル>` | `binding/type_check.rs` 12、`tests/binding_type_check.rs` 14、`tests/binding_non_exhaustive.rs` 5、`tests/binding_types.rs` 8 |
| `#[ignore` | `git grep -cE '^[[:space:]]*#\[ignore' <base> -- <ファイル>` | 上の 4 ファイルと `binding.rs` のすべてで 0 |

### 試験

| コマンド | passed | failed | ignored |
| -------- | ------ | ------ | ------- |
| `cargo test -p fandhe-silicon-core --test binding_type_check` | 14 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test binding_non_exhaustive` | 5 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --test binding_types` | 8 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --lib binding::type_check` | 12 | 0 | 0 |
| `cargo test -p fandhe-silicon-core --doc binding` | 32 | 0 | 0 |

`--lib binding::type_check` と `--doc binding` は名前の部分一致で絞るので、ほかの module の試験も混ざりうる。`--doc binding` の出力には `test result:` の行がもう 1 つあり、19 passed・0 failed・0 ignored だった。

### 公開 API の検査

`make public-api-check` は終了コード 0 で、末尾の行は `ok: 10 public API document(s) checked` で始まる。記録の行は `documents=10 public_items_total=31534`。

### 依存・unsafe（`#[ignore]` は上の「件数」節）

各 squash の差を次の形で測った。

```text
git show <sha> -U0 -- crates | grep '^[-+]' | grep -v -e '^--- ' -e '^+++ ' | grep -c unsafe
git show --name-only --format= <sha> | grep -cE 'Cargo\.(toml|lock)|deps-approved'
```

| squash | unsafe を含む差の行 | 依存の記録のファイルの差 |
| ------ | ------------------- | ------------------------ |
| `a93b2cd5` | 0 | 0 |
| `ed5c14ed` | 0 | 0 |
| `4cc0e839` | 0 | 0 |

### CI

`4cc0e839` は `8b83b282` の祖先。`4cc0e839` を head とする main の push の ci.yml の run は 50621234098（run 番号 6118）で、conclusion は success。
