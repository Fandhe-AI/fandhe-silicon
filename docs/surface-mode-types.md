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

## 確かめ方

```sh
cargo test -p fandhe-silicon-core --features graphics --lib graphics::present_mode
cargo test -p fandhe-silicon-core --features graphics --doc graphics::present_mode
cargo test -p fandhe-silicon-core --features graphics --lib graphics::composite_alpha
cargo test -p fandhe-silicon-core --features graphics --doc graphics::composite_alpha
cargo test -p fandhe-silicon-core --features graphics --lib graphics::color_space
cargo test -p fandhe-silicon-core --features graphics --doc graphics::color_space
```

## 段の表

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/6 | #19316 | 表示モードの型・既定値・一覧の作り方と解決 |
| 2/6 | #19317 | 合成の方式の型・既定値・一覧の作り方と解決 |
| 3/6 | #19318 | 色空間の型・フラグの集合・is_hdr・Auto の解決と拒否 |
