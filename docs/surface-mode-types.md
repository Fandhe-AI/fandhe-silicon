# 表示モードの型と一覧の作り方・解決（TASK-2320）

## 記録の所在

private spec 側の記録に従う（ポインタのみ）。`docs/spec/05-tasks.md` の TASK-2320。

## 所在

- 実装: `crates/core/src/graphics/present_mode.rs`・`crates/core/src/graphics/composite_alpha.rs`・`crates/core/src/graphics/color_space.rs`
- 公開のパス: `fandhe_silicon_core::graphics::{PresentMode, present_mode_list, resolve_present_mode, CompositeAlphaMode, composite_alpha_mode_list, resolve_composite_alpha_mode, SurfaceColorSpace, SurfaceColorSpaces, auto_color_space, resolve_color_space}`（feature `graphics` の裏。`graphics` モジュールは [graphics-types.md](graphics-types.md)、TASK-837）

| 関数 | 入力 | 返し |
| ---- | ---- | ---- |
| `present_mode_list` | 報告された値の列 `&[PresentMode]` | `Vec<PresentMode>` |
| `resolve_present_mode` | 要求の値と一覧 | `Result<PresentMode, ContractError>` |
| `composite_alpha_mode_list` | 報告された値の列 `&[CompositeAlphaMode]` | `Vec<CompositeAlphaMode>` |
| `resolve_composite_alpha_mode` | 要求の値と一覧 | `Result<CompositeAlphaMode, ContractError>` |
| `auto_color_space` | 形式と色空間の集合 | `Option<SurfaceColorSpace>` |
| `resolve_color_space` | 要求の値・形式・形式の一覧・色空間の集合 | `Result<SurfaceColorSpace, ContractError>` |

## 表示モードの型と関数（1/6）

`PresentMode` は 6 値（`AutoVsync`・`AutoNoVsync`・`Fifo`・`FifoRelaxed`・`Immediate`・`Mailbox`）で、`#[non_exhaustive]`。既定値は `Fifo`。数値の判別子は公開しない。どちらの関数も状態を持たず、引数を変えない。

### 一覧の作り方

| 入力 | 返し |
| ---- | ---- |
| `AutoVsync`・`AutoNoVsync` | 無視する |
| 具体の値 | 重複を除き、最初に現れた順を保つ |
| 結果に `Fifo` がある | 末尾に `AutoVsync`・`AutoNoVsync` をこの順で足す |
| 結果に `Fifo` が無い | 足さない |

### 解決

| 入力 | 返し |
| ---- | ---- |
| 要求が一覧に無い（`Auto*` を含む） | `InvalidArgument` |
| 具体の値で一覧にある | その値 |
| `Auto*` で一覧に `Fifo` が無い | `InvalidArgument` |
| `AutoVsync` | 一覧に `FifoRelaxed` があればそれ、無ければ `Fifo` |
| `AutoNoVsync` | 一覧に `Immediate` があればそれ、無ければ `Mailbox`、無ければ `Fifo` |

拒否の文は英語で、操作の名前・指定した値・一覧を含む。

### 対応するテスト

- doctest: `present_mode_list`（重複の除去・`Auto*` の無視・末尾の足し）、`resolve_present_mode`（解決と拒否）
- `present_mode.rs` の `mod tests`: `auto_vsync_prefers_fifo_relaxed_then_fifo`・`auto_no_vsync_prefers_immediate_then_mailbox_then_fifo`・`concrete_value_returned_as_is`・`auto_rejected_when_list_has_no_fifo`・`auto_rejected_when_not_in_list`・`list_without_fifo_has_no_auto`・`list_ignores_reported_auto_and_appends_once`・`default_is_fifo`

## 合成の方式の型と関数（2/6）

`CompositeAlphaMode` は 5 値（`Auto`・`Opaque`・`PreMultiplied`・`PostMultiplied`・`Inherit`）で、`#[non_exhaustive]`。既定値は `Auto`。数値の判別子は公開しない。どちらの関数も状態を持たず、引数を変えない。

### 一覧の作り方（合成の方式）

| 入力 | 返し |
| ---- | ---- |
| `Auto` | 無視する |
| 具体の値 | 重複を除き、最初に現れた順を保つ |
| 結果に `Opaque` か `Inherit` がある | 末尾に `Auto` を 1 つ足す |
| 結果にどちらも無い | 足さない |

### 解決（合成の方式）

| 入力 | 返し |
| ---- | ---- |
| 要求が一覧に無い（`Auto` を含む） | `InvalidArgument` |
| 具体の値で一覧にある | その値 |
| `Auto` で一覧に `Opaque` がある | `Opaque` |
| `Auto` で `Opaque` が無く `Inherit` がある | `Inherit` |
| `Auto` で `Opaque` も `Inherit` も無い | `InvalidArgument` |

拒否の文は英語で、操作の名前・指定した値・一覧を含む。

### 対応するテスト（合成の方式）

- doctest: `composite_alpha_mode_list`（重複の除去・`Auto` の無視・末尾の足し）、`resolve_composite_alpha_mode`（解決と拒否）
- `composite_alpha.rs` の `mod tests`: `variant_count_and_concreteness`・`default_is_auto`・`auto_prefers_opaque_then_inherit`・`concrete_value_returned_as_is`・`rejected_when_not_in_list`・`list_without_opaque_or_inherit_has_no_auto`・`auto_rejected_when_list_has_neither`・`list_ignores_reported_auto_and_appends_once`

## 色空間の型と関数（3/6）

`SurfaceColorSpace` は 8 値（`Auto`・`Srgb`・`ExtendedSrgbLinear`・`DisplayP3`・`Bt2100Pq`・`Bt2100Hlg`・`ExtendedSrgb`・`ExtendedDisplayP3`）で、`#[non_exhaustive]`。既定値は `Auto`。数値の判別子は公開しない。関数はどれも状態を持たず、引数を変えない。

### 色空間の集合

`SurfaceColorSpaces` は `u8` を持つ集合で、具体の 7 値に 1 bit ずつ当てる（`SRGB` が bit 0、`EXTENDED_SRGB_LINEAR` が bit 1、`DISPLAY_P3` が bit 2、`BT2100_PQ` が bit 3、`BT2100_HLG` が bit 4、`EXTENDED_SRGB` が bit 5、`EXTENDED_DISPLAY_P3` が bit 6）。`Auto` に当たる bit は無い。口は `empty`・`all`・`bits`・`from_bits`・`contains`・`union`・`is_empty`。`from_bits` は 7 つの外の bit が 1 つでもあれば `None`。

### 写しと `is_hdr`

| 入力 | 返し |
| ---- | ---- |
| `flag`: 具体の 7 値 | 対応する 1 bit の集合 |
| `flag`: `Auto` | `None` |
| `is_hdr`: `ExtendedSrgbLinear`・`ExtendedSrgb`・`ExtendedDisplayP3`・`Bt2100Pq`・`Bt2100Hlg` | 真 |
| `is_hdr`: `Auto`・`Srgb`・`DisplayP3` | 偽 |

### `Auto` の選び方

| 入力 | 返し |
| ---- | ---- |
| 形式が `Rgba16Float` で集合に `EXTENDED_SRGB_LINEAR` がある | `ExtendedSrgbLinear` |
| 上でなく、集合に `SRGB` がある | `Srgb` |
| どちらも無い | `None` |

`DisplayP3`・`Bt2100Pq`・`Bt2100Hlg`・`ExtendedSrgb`・`ExtendedDisplayP3` は選ばない。

### 解決

| 入力 | 返し |
| ---- | ---- |
| 具体の値で集合にフラグがある | その値 |
| 具体の値で集合にフラグが無い | `InvalidArgument` |
| `Auto` で形式が形式の一覧に無い | `InvalidArgument` |
| `Auto` で形式が一覧にある | `auto_color_space` の結果 |
| `Auto` で `auto_color_space` が `None` | `InvalidArgument` |

拒否の文は英語で、操作の名前・形式・指定した色空間・集合（または形式の一覧）を含む。

### 対応するテスト（色空間）

- doctest: 集合の `all`・`empty`・`bits`・`from_bits`・`contains`・`union`・`is_empty`、`flag`、`is_hdr`、`auto_color_space`、`resolve_color_space`
- `color_space.rs` の `mod tests`: `variant_count`・`flag_bit_positions`・`from_bits_rejects_outside_bits`・`default_is_auto`・`is_hdr_all_values`・`auto_color_space_branches`・`resolve_color_space_branches`

## 表示モードと合成の方式の全組の試験（4/6）

外の crate の試験 `crates/core/tests/surface_present_alpha.rs`（feature `graphics`）が、公開のパス `fandhe_silicon_core::graphics::…` から次の入力を全部当てる。期待値は試験の側で独立に組む。値の数は `#[non_exhaustive]` のため外からは数えない。

| 対象 | 入力の組 | 期待 |
| ---- | -------- | ---- |
| `present_mode_list` | 具体の 4 値の部分集合 16 通り | 入力の順。`Fifo` を含む 8 通りだけ末尾に `AutoVsync`・`AutoNoVsync` |
| `present_mode_list` | 逆順・各値 2 回・`Auto*` 混在の入力 | 最初に現れた順の重複なしの具体の値と、条件つきの末尾 2 値 |
| `resolve_present_mode` | 16 通りの一覧 x 要求 6 値 | 具体の値は一覧にあればそのまま。`AutoVsync` は `FifoRelaxed`、無ければ `Fifo`。`AutoNoVsync` は `Immediate`、`Mailbox`、`Fifo` の順。一覧に無い値と、`Fifo` の無い一覧の `Auto*` は `InvalidArgument` |
| `resolve_present_mode` | `Fifo` を含まない手で組んだ一覧 | `Auto*` は `InvalidArgument`（panic しない） |
| `composite_alpha_mode_list` | 具体の 4 値の部分集合 16 通り | `Opaque` か `Inherit` を含む 12 通りだけ末尾に `Auto`（残り 4 通りは載らない） |
| `composite_alpha_mode_list` | 逆順・各値 2 回・`Auto` 混在の入力 | 重複なしの具体の値と、条件つきの `Auto` が 1 つ |
| `resolve_composite_alpha_mode` | 16 通りの一覧 x 要求 5 値 | `Auto` は `Opaque`、無ければ `Inherit`。`PreMultiplied`・`PostMultiplied` には解決しない。一覧に無い値は `InvalidArgument` |
| 両方の解決 | 拒否した全入力 | 文は ASCII（英語）で、操作の名前で始まり、指定した値の名前を含む |
| 既定値・純粋さ | 全部分集合 | `PresentMode::default()` は `Fifo`、`CompositeAlphaMode::default()` は `Auto`。2 回呼んで同じ結果で、引数は変わらない |

試験の名前: `present_mode_list_all_subsets`・`present_mode_list_order_duplicates_and_auto`・`present_mode_resolve_all_subsets`・`present_mode_resolve_hand_built_list_without_fifo`・`present_mode_reject_message`・`defaults`・`composite_alpha_mode_list_all_subsets`・`composite_alpha_mode_list_order_duplicates_and_auto`・`composite_alpha_mode_resolve_all_subsets`・`composite_alpha_mode_resolve_hand_built_list_without_opaque_or_inherit`・`composite_alpha_mode_reject_message`・`calls_are_pure`

## 色空間の全組の試験（5/6）

外の crate の試験 `crates/core/tests/surface_color_space.rs`（feature `graphics`）が、公開のパス `fandhe_silicon_core::graphics::…` から次の入力を全部当てる。期待値は試験の側で独立に組む。値の数は `#[non_exhaustive]` のため外からは数えない。

| 対象 | 入力の組 | 期待 |
| ---- | -------- | ---- |
| `is_hdr` | 8 値 | 真は `ExtendedSrgbLinear`・`ExtendedSrgb`・`ExtendedDisplayP3`・`Bt2100Pq`・`Bt2100Hlg` の 5 値、偽は `Auto`・`Srgb`・`DisplayP3` の 3 値 |
| `flag` | 具体の 7 値と `Auto` | 具体の値は互いに異なる 1 bit（和が `all()`）、`Auto` は `None` |
| 集合の操作 | `from_bits` の 0〜255、`union`・`contains` の 128 x 128 | 7 bit の外を含む値は `None`。`union` は bit の和、`contains` は包含。`empty`・`all`・`is_empty` |
| `auto_color_space` | 3 形式 x 集合 128 通り | `Rgba16Float` で `EXTENDED_SRGB_LINEAR` があれば `ExtendedSrgbLinear`、無くて `SRGB` があれば `Srgb`、どちらも無ければ `None`。ほかの形式は `SRGB` があれば `Srgb`、無ければ `None`。ほかの値は返らない |
| `resolve_color_space` | 具体の 7 値 x 集合 128 通り x 3 形式 x 形式の一覧 8 通り | 集合にフラグがあればそのまま、無ければ `InvalidArgument`（形式・一覧に依らない）。`ExtendedDisplayP3` を含まない集合 64 通りは拒否 |
| `resolve_color_space` | `Auto` x 3 形式 x 形式の一覧 8 通り x 集合 128 通り | 形式が一覧に無ければ `InvalidArgument`。あれば `auto_color_space` の結果、`None` なら `InvalidArgument` |
| 拒否の文 | 拒否した全入力 | ASCII（英語）で、操作の名前で始まり、指定した色空間と形式の名前を含む |
| 古い集合の値 | 全集合で選んだ具体の値を `SRGB` だけの集合で解決 | `SRGB` 以外は `InvalidArgument`（形式の一覧の有無に依らない） |
| 既定値・純粋さ | 全入力 | `SurfaceColorSpace::default()` は `Auto`。2 回呼んで同じ結果で、引数は変わらない |

試験の名前: `is_hdr_all_values`・`flag_maps_concrete_values_to_distinct_bits`・`set_operations`・`auto_color_space_all_formats_and_sets`・`resolve_concrete_all_sets`・`resolve_auto_all_inputs`・`resolve_reject_message`・`stale_set_entry_is_rejected`・`default_is_auto`・`calls_are_pure`

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features graphics --lib graphics::present_mode
cargo test -p fandhe-silicon-core --features graphics --doc graphics::present_mode
cargo test -p fandhe-silicon-core --features graphics --lib graphics::composite_alpha
cargo test -p fandhe-silicon-core --features graphics --doc graphics::composite_alpha
cargo test -p fandhe-silicon-core --features graphics --lib graphics::color_space
cargo test -p fandhe-silicon-core --features graphics --doc graphics::color_space
cargo test -p fandhe-silicon-core --features graphics --test surface_present_alpha
cargo test -p fandhe-silicon-core --features graphics --test surface_color_space
```

## 公開 API の検査と完了の条件の確かめ（6/6）

6/6（#19321）の時点で本リポで観測できた事実だけを記録する（ポインタ: `docs/spec/05-tasks.md` の TASK-2320）。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | 型と関数が feature `graphics` の裏に公開されている | `grep -n 'mod present_mode\|pub use present_mode\|mod composite_alpha\|pub use composite_alpha\|mod color_space\|pub use color_space' crates/core/src/graphics.rs`・`cargo check -p fandhe-silicon-core --features graphics`・`cargo check -p fandhe-silicon-core` | `graphics.rs:1478`〜`:1487` に 3 つの `mod` と `pub use`・終了コードはどちらも 0 |
| 2 | 試験の宣言の数 | `grep -c '#\[test\]'` | `present_mode.rs` 8・`composite_alpha.rs` 8・`color_space.rs` 7・`tests/surface_present_alpha.rs` 12・`tests/surface_color_space.rs` 10 |
| 3 | 表示モードと合成の方式の全組の試験 | `cargo test -p fandhe-silicon-core --features graphics --test surface_present_alpha` | `present_mode_list_all_subsets`・`present_mode_list_order_duplicates_and_auto`・`present_mode_resolve_all_subsets`・`present_mode_resolve_hand_built_list_without_fifo`・`present_mode_reject_message`・`defaults`・`composite_alpha_mode_list_all_subsets`・`composite_alpha_mode_list_order_duplicates_and_auto`・`composite_alpha_mode_resolve_all_subsets`・`composite_alpha_mode_resolve_hand_built_list_without_opaque_or_inherit`・`composite_alpha_mode_reject_message`・`calls_are_pure` の 12 本が passed |
| 4 | 色空間の全組の試験 | `cargo test -p fandhe-silicon-core --features graphics --test surface_color_space` | `is_hdr_all_values`・`flag_maps_concrete_values_to_distinct_bits`・`set_operations`・`auto_color_space_all_formats_and_sets`・`resolve_concrete_all_sets`・`resolve_auto_all_inputs`・`resolve_reject_message`・`stale_set_entry_is_rejected`・`default_is_auto`・`calls_are_pure` の 10 本が passed |
| 5 | crate の中の試験と doctest | `--features graphics` で `--lib graphics::present_mode`・`--lib graphics::composite_alpha`・`--lib graphics::color_space`・`--doc graphics::present_mode`・`--doc graphics::composite_alpha`・`--doc graphics::color_space` | 8 passed・8 passed・7 passed・2 passed・2 passed・11 passed（failed は全部 0） |
| 6 | 公開 API の検査 | `make public-api-check`・`make public-name-check`・`make public-api-webgpu-check`・`make public-api-sdk-check`・`make core-deps-check`・`make doctest-error-code-check` | 終了コードはいずれも 0。`record:` の行は `public_items_total=21221`（wgpu 系の参照 0）・`public_items_total=18516 name_hits_total=0 source_hits_total=0 field_hits_total=0`・`public_items_total=4726 blocking_wait_names_total=0 pipeline_input_violations_total=0`・`sdk_type_refs_total=0 sdk_other_refs_total=0`・`unexpected=0 missing=0 forward_violations=0`。`doctest-error-code-check` は `doctest error codes ok` |
| 7 | 依存 0・unsafe 0 | 5 つの実装・試験の PR の `git show --stat <sha> -- Cargo.lock deps-approved.toml`・`git show <sha> -- crates` の変更行の `unsafe` の数・5 つのファイルの `grep -c unsafe`・`grep -n forbid crates/core/src/lib.rs`・`cargo tree -p fandhe-silicon-core -e normal --depth 1` | 2 つのファイルの差は全 PR で 0 行。`crates` の変更行の `unsafe` は全 PR で 0。5 つのファイルの `unsafe` は 0。`lib.rs:51` に `#![forbid(unsafe_code)]`。`crates/core/Cargo.toml` の差は `[[test]]` の `surface_present_alpha`・`surface_color_space`（`required-features = ["graphics"]`）だけ。`cargo tree` は 1 行（`fandhe-silicon-core` だけ） |
| 8 | crate 全体の試験 | `cargo test -p fandhe-silicon-core --features graphics` | 合計 1270 passed・0 failed・0 ignored・終了コード 0 |

品質ゲートの終了コード: `make check`・`make verify`・`make deny`・`make deps-check`・`make build-profiles`・`make wasm-verify` はいずれも 0。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-2320）。確かめた base は `c9234cad56c9c70331daa82cd7284652546fd76b`。

### 再実行の契機

- `crates/core/src/graphics/present_mode.rs`・`crates/core/src/graphics/composite_alpha.rs`・`crates/core/src/graphics/color_space.rs`・`crates/core/tests/surface_present_alpha.rs`・`crates/core/tests/surface_color_space.rs` を変えたとき。
- 公開 API の検査のスクリプトを変えたとき。

## 段の表

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/6 | #19316 | 表示モードの型・既定値・一覧の作り方と解決 |
| 2/6 | #19317 | 合成の方式の型・既定値・一覧の作り方と解決 |
| 3/6 | #19318 | 色空間の型・フラグの集合・is_hdr・Auto の解決と拒否 |
| 4/6 | #19319 | 表示モードと合成の方式の全組の試験 |
| 5/6 | #19320 | 色空間の全組の試験 |
| 6/6 | #19321 | 公開 API の検査と完了の条件の確かめ（本頁の 6/6 の節） |
