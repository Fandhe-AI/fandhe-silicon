# 束縛の宣言・束縛の組・配置・パイプラインの配置の公開の型（TASK-419）の所在と本リポの現状

TASK-419 の作業の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
対応づけは TASK-419 のポインタだけにする。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-419。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 公開に足した名前

すべて `crates/core/src/binding.rs`（`fandhe_silicon_core::binding`。feature の条件なし）。

| 名前 | 種類 |
| ---- | ---- |
| `BindingDeclaration` | 構造体（`#[non_exhaustive]`。`binding`・`visibility`・`ty` が `pub`。`new` で作る） |
| `BindingType` | enum（`#[non_exhaustive]`。変種は `Buffer { ty }` だけで、変種も `#[non_exhaustive]`。`buffer` で作る） |
| `BufferBindingType` | enum（`#[non_exhaustive]`。`Uniform`・`Storage { read_only }`） |
| `ShaderStageSet` | 構造体（内部のビットは非公開。`NONE`・単独の 9 値・`VERTEX_FRAGMENT` の定数、`is_empty`・`contains`・`BitOr`・`BitOrAssign`） |
| `BindGroupLayoutDescriptor<'a>` | 構造体（`#[non_exhaustive]`。`entries` が `pub`。`new` で作る） |
| `BindGroupLayout` | 構造体（欄は非公開。`entries()` で読む） |
| `PipelineLayoutDescriptor<'a>` | 構造体（`#[non_exhaustive]`。`bind_group_layouts`・`immediate_size` が `pub`。`new` で作る） |
| `PipelineLayout` | 構造体（欄は非公開。`bind_group_layouts()`・`immediate_size()` で読む。寿命の引数を持たない） |
| `BindingResource<'a>` | enum（`#[non_exhaustive]`。変種は `Buffer` だけ） |
| `BufferBinding<'a>` | 構造体（`#[non_exhaustive]`。`buffer`・`offset`・`size` が `pub`。`size` は `Option<NonZeroU64>`。`new` で作る） |
| `BindGroupEntry<'a>` | 構造体（`#[non_exhaustive]`。`binding`・`resource` が `pub`。`new` で作る） |
| `BindGroup<'a>` | 構造体（欄は非公開。`Clone`・`Copy` なし。`layout()`・`entries()` で読む） |
| `__backend_new`・`__backend_device_id` | `BindGroupLayout`・`PipelineLayout`・`BindGroup` の `#[doc(hidden)]` の口（背後実装向け） |

## 本リポの現状

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 束縛の種類 | `BindingType` の変種は `Buffer` だけ。読み書きの別は `BufferBindingType::Storage { read_only }` の中にある | `crates/core/tests/binding_types.rs` |
| 可視性 | `ShaderStageSet` の単独の定数 9 値は互いに重ならず、`VERTEX_FRAGMENT` は `VERTEX | FRAGMENT` に等しい。ビット列から値は作れない（`bits`・`empty` と照らしの関数は TASK-2000 の節） | `binding_types.rs`、rustdoc の `compile_fail,E0423` |
| 構築の口 | 外の crate は `#[non_exhaustive]` の型を構造体式で作れず、`new` / `buffer` を使う | rustdoc の `compile_fail,E0639` |
| 網羅の `match` | `BindingType`・`BufferBindingType`・`BindingResource` の `match` は `_` の腕が要る | `crates/core/tests/binding_non_exhaustive.rs`、rustdoc の `compile_fail,E0004` |
| 純粋なデータ | `BindGroupLayout`・`PipelineLayout` は宣言・配置の写しを持ち、作った元の値を落としても読める。`Clone` と `PartialEq` を持つ | `binding_types.rs` |
| 組の借用 | `BindGroup` は配置と資源を借用し、`Clone` を持たない。組が生きている間は資源・配置を手放せない | rustdoc の `compile_fail,E0599`・`E0505`・`E0597` |
| 項目の写し | `BindGroup::__backend_new` は項目を複製して持ち、呼び手の配列を借用し続けない | `binding_types.rs` |
| 検査 | `__backend_new` は番号の重なり・`immediate_size`・種類と資源の食い違いなどを検査せず、渡された値をそのまま写す。読み出しも渡された値を返すだけで失敗しない | `binding_types.rs`（渡した値が読めること・重なる番号や 4 の倍数でない `immediate_size` などもそのまま写すこと） |
| 範囲の外 | 値を作る操作・作成時の検査・下位の API へ渡す口は無い（`bits`・`empty` と可視性の照らしの関数、それが返す `Result` は TASK-2000 の節） | `crates/core/src/binding.rs` |
| 外部依存 | 足していない（`Cargo.lock`・`deps-approved.toml` は変更なし）。`unsafe` は無い | `make deps-check` |

## 対応するテスト

| テスト | 内容 |
| ------ | ---- |
| `crates/core/tests/binding_types.rs` | 宣言の欄と複製、種類の区別と `match`、可視性の重ならない定数と和、2 つの配置の写しと空き、組の配置の借用と項目の写し |
| `crates/core/tests/binding_non_exhaustive.rs` | 3 つの列挙が別の crate から `_` の腕つきでだけ `match` できること |
| `binding.rs` の rustdoc（`compile_fail,E0639`） | 宣言・種類の変種・2 つの記述子・`BufferBinding`・`BindGroupEntry` の構造体式が拒まれること。それぞれ通る書き方の陽性対照つき |
| 同（`compile_fail,E0004`・`E0423`） | `_` の腕のない `match`、`ShaderStageSet(1)` が拒まれること |
| 同（`compile_fail,E0451`） | `BindGroupLayout`・`PipelineLayout`・`BindGroup` の構造体式が拒まれること |
| 同（`compile_fail,E0599`・`E0505`・`E0597`） | `BindGroup` の `clone`、組が生きている間の資源・配置の手放しが拒まれること。資源を組の後に手放す書き方の陽性対照つき |

## 確かめ方

```bash
cargo test -p fandhe-silicon-core --test binding_types --test binding_non_exhaustive
cargo test -p fandhe-silicon-core --doc binding
make verify && make check && make deny
make public-api-check && make public-name-check && make public-api-webgpu-check && make wasm-verify
```

## 可視性の値の口と照らしの関数（TASK-2000）

置き場は `crates/core/src/binding/visibility_check.rs`（`ShaderStageSet` の 2 つの口は `binding.rs`）。公開のパスは `binding::`。

| 名前 | 種類 | 内容 |
| ---- | ---- | ---- |
| `ShaderStageSet::empty` | 関数 | 空の集合（`NONE` と等しい） |
| `ShaderStageSet::bits` | 関数 | ビットの値を返す |
| `visibility_requirements` | 関数 | 可視性が要る機能の要求の列（mesh 系が先、ray tracing 系が後。段階は呼び手が渡す） |
| `check_visibility_capability` | 関数 | 描画の口が無いと `COMPUTE` 以外を拒み、あれば要求を能力の問合せに当てる |
| `StageBindings`・`StageUse` | 型 | 段と、その段が使う束縛（取り出した列か、取り出していないか） |
| `validate_stage_visibility` | 関数 | 配置に対し、段ごとの使用の可視性を照らす |

- 拒否の値は、描画の口が無いときが `Unsupported`、機能の不足が `CapabilityInsufficient`、段の照らしが `InvalidArgument`（文字列の頭は `C2:`）
- 取り出していない段は、配置のすべての項目を使うものとして照らす。同じ番号の項目が複数あるときは、すべてが段を含むときだけ通る
- 確かめ方: `cargo test -p fandhe-silicon-core --doc binding` と `cargo test -p fandhe-silicon-core --lib visibility_check`

## 可視性の値と照らしの試験（TASK-2000）

試験は `crates/core/tests/binding_visibility.rs`。外の crate から公開のパスだけで次を確かめる。

- 値の固定: 11 個の定数のビット、単独の 9 値が互いに重ならないこと、空の集合と和
- 試験の中の 2 つの版の変換の表: 3 つの列の名前がそろうこと、版の間で値の違う名前がちょうど 6 つであること、表に無いビットは一部だけを写さず拒むこと（公開 API に変換の口は無いので、この表の試験は試験内の定数と変換だけを確かめ、製品コードの退行は検出しない）
- 能力の照らし: 描画の口が無いときの `Unsupported`、機能の不足の `CapabilityInsufficient`（欄は 3 つとも完全一致）、要求の順と段階が呼び手の渡す値であること、`NONE`・`COMPUTE` では能力を問い合わせないこと
- 段の照らし: 取り出していない段と取り出した段の拒否、単独でない段の拒否、段・グループ・束縛の番号の小さい順、`None` のグループの扱い、文字列の全文の固定、入力を変えないこと

確かめ方: `cargo test -p fandhe-silicon-core --test binding_visibility`

## 関連

storage texture の束縛のアクセスの値の型 `StorageTextureAccess` と、束縛の用途・シェーダーとの照合の純粋関数は `texture` モジュールにある（[storage-texture-access.md](storage-texture-access.md)、TASK-1944）。今の `BindingType` の変種は `Buffer` だけである。

バッファの範囲・全体から `BufferBinding`・`BindingResource` を作る口は `memory` モジュールにある（[buffer-slice.md](buffer-slice.md)、TASK-311）。
