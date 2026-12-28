# 範囲外のアクセスの保証の鍵と階の型（TASK-1586）と Vulkan の守り（TASK-1587）と Metal の鍵の値と束縛の前のアクセスの試験（TASK-1590）と CUDA の鍵の値（TASK-1591）の所在と本リポの現状

TASK-1586 の作業と、TASK-1587 の Vulkan の背後実装の守りと、TASK-1590 の Metal の背後実装の鍵の値と試験と、TASK-1591 の CUDA の背後実装の鍵の値の所在と、本リポの現状の事実を置く。spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1586。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 鍵と階の型（2/6）

### 所在

- ファイル: `crates/core/src/out_of_bounds_access.rs`
- 公開のパス: `fandhe_silicon_core::out_of_bounds_access`（feature の条件なし）
- 鍵は `FeatureId` の `pub const` で 5 件。一覧は `OUT_OF_BOUNDS_ACCESS_KEYS`（長さ 5・下の表の順）
- 一覧は `FEATURE_QUERY_KEYS`（79 件）とは別で、重ならない

| 定数 | 文字列 |
| ---- | ------ |
| `OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED` | `cap:OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED` |
| `OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO` | `cap:OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO` |
| `OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO` | `cap:OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO` |
| `OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING` | `cap:OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING` |
| `OUT_OF_BOUNDS_ACCESS_PER_PIPELINE` | `cap:OUT_OF_BOUNDS_ACCESS_PER_PIPELINE` |

### 階の型

| 型 | 値（弱い順） |
| -- | ------------ |
| `BufferOutOfBoundsTier` | `Baseline`・`ZeroOrDiscard` |
| `ImageOutOfBoundsTier` | `Baseline`・`ZeroRead` |

- 2 つとも `non_exhaustive` で、`Ord` は宣言の順
- `is_at_least(self, floor)` は `self >= floor`
- バッファ側と画像側は別の型で、互いの比較・変換は無い
- `Baseline` より弱い値は無い

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib out_of_bounds_access
cargo test -p fandhe-silicon-core --doc -- out_of_bounds_access::
```

## 有効な階と要求の照らし（3/6）

### 型と関数

| 名前 | 内容 |
| ---- | ---- |
| `OutOfBoundsTiers` | バッファ側と画像側の階の組。組としての順序は無い。`BASELINE` は両方が規定 |
| `OutOfBoundsTierInputs` | `device_default`・`declared`・`pipeline_floor`・`stage_floor` の 4 つの入力（名前付きの欄） |
| `OutOfBoundsTierInputs::effective` | 軸ごとに 4 つの入力の最大を返す。弱める入力は無い |
| `OutOfBoundsTierInputs::requirements` | 要求の並び（`Vec<Requirement>`）を返す。`ComputeOps::create_pipeline_with_requirements` へそのまま渡せる |
| `OutOfBoundsTierInputs::check` | 並びを `Capabilities::query_ex` の値に照らす |
| `check_out_of_bounds_access_rules` | 5 鍵の値の規則の違反を全件返す（`OutOfBoundsAccessRuleViolation`） |

### 要求の並び

- 有効な階が、`device_default` と `declared` を合わせた階を超える軸だけ要求を積む（`required` は常に `S2`）
- 順は「バッファの階の鍵 → 画像の階の鍵 → パイプライン単位の鍵」。階の鍵を 1 件でも積んだときだけ、最後にパイプライン単位の鍵を 1 件積む
- 超える軸が無ければ空で、`check` は問合せずに `Ok(())` を返す

### 照らしの返す値

- 並びの順に引き、満たさない最初の 1 件で `ContractError::CapabilityInsufficient { feature, required, actual }`
- `actual` は引いた値そのまま（`S0` と `Unsupported` は区別される）

### 鍵の値の規則

- 値は `S0`・`S2`・`Unsupported` のどれか。それ以外は `UnexpectedLevel`
- バッファの 0 の鍵が `S2` で閉じ込めの鍵が `S2` でないとき `BufferZeroWithoutContained`

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --lib out_of_bounds_access
cargo test -p fandhe-silicon-core --doc -- out_of_bounds_access::
```

## 公開のパスからの試験（4/6）

### 所在

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/out_of_bounds_access_rules.rs` | 鍵の形・値の規則・有効な階・階の型。外の crate から公開のパスだけで引く。`test-support` が要る |

- 期待値は実装の関数から作らず、鍵の文字列と問合せの値をリテラルで書く
- 有効な階の期待は、4 つの入力に強い値があるかどうかから試験の中で求める

### 試験の入力と期待

| 試験 | 入力 → 期待 |
| ---- | ----------- |
| 鍵の形 | 5 鍵 → 文字列は 5 つで互いに異なり、接頭辞は共通。79 件の一覧には入らず、一覧の件数は 79 のまま |
| 値の返り | 各鍵に `S2`・`Unsupported`・`S0` を入れた表 → どの引き方でも入れた値のまま。ほかの鍵には漏れない |
| 行の無い鍵 | 1 鍵だけ行のある表 → 行のある鍵はその値、ほかの 4 鍵は一覧に無い鍵の値 |
| バッファの 0 の鍵 | 0 の鍵が `S2` で閉じ込めの鍵が `S0`・`Unsupported` → 違反 1 件。閉じ込めが `S2`、または 0 の鍵が `S2` でない → 違反なし |
| 有効な階 | 4 つの入力の 256 通り → 軸ごとの最大。どの入力よりも弱くならない |
| 弱めない | 宣言が何であっても、デバイスの既定と 2 つの下限が規定 → 有効な階は宣言のまま。要求は空 |
| 入力の欄 | 4 つの階の欄だけを持つ。欄が増えると分解の式がコンパイルできない |
| バッファ側の階 | 逆順を `sort` → `Baseline`、`ZeroOrDiscard` の順。外の crate の `match` に `_` が要る |
| 画像側の階 | 逆順を `sort` → `Baseline`、`ZeroRead` の順。外の crate の `match` に `_` が要る |

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --features test-support --test out_of_bounds_access_rules
```

## 要求の照らしと結果の保証の試験（5/6）

### 所在

| ファイル | 内容 |
| -------- | ---- |
| `crates/core/tests/out_of_bounds_access_check.rs` | 要求の照らし・要求を既存の操作へ渡す流れ・結果の保証の判定。外の crate から公開のパスだけで引く。`test-support` は要らない |

- 期待する鍵・階・値はリテラルで書き、実装の関数から作らない
- 結果の保証の判定（バッファの 0 か破棄・バッファの閉じ込め・画像の 0 の読み）は、試験のファイルの中の非公開の関数で、公開の型ではない

### 試験の入力と期待

| 試験 | 入力 → 期待 |
| ---- | ----------- |
| 満たす | 3 鍵が `S2` → バッファだけ・画像だけ・両方の下限のどれも `Ok` |
| 階の鍵が足りない | 階の鍵が `Unsupported`・`S0`・`S1` → `feature` は階の鍵、`required` は `S2`、`actual` は引いた値。`S0` と `Unsupported` は区別される |
| パイプライン単位の鍵だけが足りない | 階の鍵は `S2`、パイプライン単位の鍵が `Unsupported`・`S0` → `feature` はパイプライン単位の鍵 |
| 要求が無い | 下限が宣言か device の既定以下 → `requirements()` は空で、能力の無い device でも `check` は `Ok` |
| 不足の順 | 3 鍵とも不足 → バッファ、画像、パイプライン単位の順に最初の不足を返し、1 つずつ `S2` にすると次へ移る |
| パイプラインとステージ | 一方がバッファ、他方が画像の下限（逆も）→ 足りない側の鍵が `feature` |
| 既存の操作へ渡す | `requirements()` の出力を `create_pipeline_with_requirements` へ → 満たせば印が要求の列を持つ。足りなければ `check` と同じエラーで、印は作られない。空なら能力が無くても作れる |
| 既定の本体 | `create_pipeline` だけの型に空でない並び → `UnsupportedExtensionDefault` |
| 結果の保証 | バッファの 0 か破棄は `Zero`・`Discarded` だけ真。閉じ込めは範囲内だけ真で、桁あふれは偽。画像は RGB が 0 で A が 0 か 1 のときだけ真 |

### 確かめ方

```sh
cargo test -p fandhe-silicon-core --test out_of_bounds_access_check
```

## 完了の条件の確かめ（6/6）

TASK-1586 の 2/6〜5/6 が足したものを、base `dfe1a570eb51667a4119f75d8117bec2d60aa31b` で 1 つずつ引いた出力を置く。記録の正は private spec 側の記録に従う（ポインタのみ）。

### 鍵・型・関数・試験の所在

定数・型・自由関数は `git grep -nE '^pub (const|enum|struct|fn) <名前>\b' <base> -- crates/core/src/out_of_bounds_access.rs`、関連関数と関連定数は `git grep -nE '^    pub (const|fn) <名前>\b' <base> -- crates/core/src/out_of_bounds_access.rs`、module の公開は `git grep -n '^pub mod out_of_bounds_access;' <base> -- crates/core/src/lib.rs`、試験は各段が足した `#[test]` の関数名を `git grep -nE '^ *fn <名前>\(' <base> -- <ファイル>` で引いた。出力は `パス:行:宣言` の形。

#### 2/6（`f568df7e`）

```text
crates/core/src/lib.rs:140:pub mod out_of_bounds_access;
crates/core/src/out_of_bounds_access.rs:14:pub const OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED: FeatureId =
crates/core/src/out_of_bounds_access.rs:18:pub const OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO: FeatureId =
crates/core/src/out_of_bounds_access.rs:22:pub const OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO: FeatureId =
crates/core/src/out_of_bounds_access.rs:26:pub const OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING: FeatureId =
crates/core/src/out_of_bounds_access.rs:30:pub const OUT_OF_BOUNDS_ACCESS_PER_PIPELINE: FeatureId =
crates/core/src/out_of_bounds_access.rs:49:pub const OUT_OF_BOUNDS_ACCESS_KEYS: &[FeatureId] = &[
crates/core/src/out_of_bounds_access.rs:70:pub enum BufferOutOfBoundsTier {
crates/core/src/out_of_bounds_access.rs:98:pub enum ImageOutOfBoundsTier {
crates/core/src/out_of_bounds_access.rs:80:    pub fn is_at_least(self, floor: Self) -> bool {
crates/core/src/out_of_bounds_access.rs:108:    pub fn is_at_least(self, floor: Self) -> bool {
crates/core/src/out_of_bounds_access.rs:402:    fn keys_are_five_distinct() {
crates/core/src/out_of_bounds_access.rs:412:    fn keys_have_common_prefix_and_upper_suffix() {
crates/core/src/out_of_bounds_access.rs:427:    fn key_strings_are_fixed() {
crates/core/src/out_of_bounds_access.rs:441:    fn keys_do_not_overlap_feature_query_keys() {
crates/core/src/out_of_bounds_access.rs:449:    fn buffer_tier_order_and_is_at_least() {
crates/core/src/out_of_bounds_access.rs:459:    fn image_tier_order_and_is_at_least() {
```

#### 3/6（`bde984dc`）

```text
crates/core/src/out_of_bounds_access.rs:124:pub struct OutOfBoundsTiers {
crates/core/src/out_of_bounds_access.rs:164:pub struct OutOfBoundsTierInputs {
crates/core/src/out_of_bounds_access.rs:315:pub enum OutOfBoundsAccessRuleViolation {
crates/core/src/out_of_bounds_access.rs:362:pub fn check_out_of_bounds_access_rules<C: Capabilities + ?Sized>(
crates/core/src/out_of_bounds_access.rs:133:    pub const BASELINE: Self = Self {
crates/core/src/out_of_bounds_access.rs:178:    pub fn effective(self) -> OutOfBoundsTiers {
crates/core/src/out_of_bounds_access.rs:212:    pub fn requirements(self) -> Vec<Requirement> {
crates/core/src/out_of_bounds_access.rs:289:    pub fn check<C: Capabilities + ?Sized>(self, caps: &C) -> Result<(), ContractError> {
crates/core/src/out_of_bounds_access.rs:553:    fn effective_is_axiswise_max_for_all_combinations() {
crates/core/src/out_of_bounds_access.rs:575:    fn effective_keeps_declared_over_baseline_floors() {
crates/core/src/out_of_bounds_access.rs:581:    fn requirements_empty_when_floors_are_baseline() {
crates/core/src/out_of_bounds_access.rs:586:    fn requirements_order_and_required_level() {
crates/core/src/out_of_bounds_access.rs:603:    fn requirements_skip_axes_already_held() {
crates/core/src/out_of_bounds_access.rs:628:    fn check_ok_when_all_satisfied() {
crates/core/src/out_of_bounds_access.rs:634:    fn check_reports_tier_key_with_actual_value() {
crates/core/src/out_of_bounds_access.rs:645:    fn check_reports_per_pipeline_key_when_tier_key_ok() {
crates/core/src/out_of_bounds_access.rs:654:    fn check_moves_to_next_shortfall() {
crates/core/src/out_of_bounds_access.rs:667:    fn check_does_not_query_for_empty_requirements() {
crates/core/src/out_of_bounds_access.rs:674:    fn check_uses_query_ex_value() {
crates/core/src/out_of_bounds_access.rs:689:    fn rules_accept_uniform_levels() {
crates/core/src/out_of_bounds_access.rs:699:    fn rules_require_contained_for_buffer_zero() {
crates/core/src/out_of_bounds_access.rs:714:    fn rules_reject_unexpected_levels_and_collect_all() {
```

#### 4/6（`0f9f24d5`）

```text
crates/core/tests/out_of_bounds_access_rules.rs:76:fn keys_are_five_distinct_strings_outside_the_feature_list() {
crates/core/tests/out_of_bounds_access_rules.rs:110:fn each_key_returns_the_table_value_unchanged() {
crates/core/tests/out_of_bounds_access_rules.rs:129:fn key_without_a_row_returns_the_unlisted_value() {
crates/core/tests/out_of_bounds_access_rules.rs:150:fn buffer_zero_at_s2_needs_contained_at_s2() {
crates/core/tests/out_of_bounds_access_rules.rs:177:fn effective_tier_is_the_strongest_of_all_input_combinations() {
crates/core/tests/out_of_bounds_access_rules.rs:223:fn baseline_floors_do_not_weaken_the_declared_tier() {
crates/core/tests/out_of_bounds_access_rules.rs:238:fn tier_inputs_have_only_four_tier_fields() {
crates/core/tests/out_of_bounds_access_rules.rs:267:fn buffer_tier_is_ordered_and_stays_non_exhaustive() {
crates/core/tests/out_of_bounds_access_rules.rs:286:fn image_tier_is_ordered_and_stays_non_exhaustive() {
```

#### 5/6（`dfe1a570`）

```text
crates/core/tests/out_of_bounds_access_check.rs:337:fn buffer_zero_holds(o: BufferOutcome) -> bool {
crates/core/tests/out_of_bounds_access_check.rs:342:fn buffer_contained_holds(o: BufferOutcome, bound: core::ops::Range<u64>) -> bool {
crates/core/tests/out_of_bounds_access_check.rs:352:fn image_zero_holds(rgba: [f32; 4]) -> bool {
crates/core/tests/out_of_bounds_access_check.rs:155:fn check_passes_when_keys_are_s2() {
crates/core/tests/out_of_bounds_access_check.rs:164:fn check_reports_unsupported_tier_key() {
crates/core/tests/out_of_bounds_access_check.rs:172:fn check_distinguishes_s0_from_unsupported() {
crates/core/tests/out_of_bounds_access_check.rs:181:fn check_carries_the_queried_value_of_the_tier_key() {
crates/core/tests/out_of_bounds_access_check.rs:191:fn check_reports_per_pipeline_key_when_only_it_is_short() {
crates/core/tests/out_of_bounds_access_check.rs:201:fn no_requirement_when_floors_do_not_exceed_what_is_held() {
crates/core/tests/out_of_bounds_access_check.rs:225:fn check_reports_the_first_shortage_in_order() {
crates/core/tests/out_of_bounds_access_check.rs:239:fn pipeline_and_stage_floors_are_checked_per_axis() {
crates/core/tests/out_of_bounds_access_check.rs:252:fn requirements_pass_through_create_pipeline_with_requirements() {
crates/core/tests/out_of_bounds_access_check.rs:281:fn short_requirements_are_rejected_without_creating() {
crates/core/tests/out_of_bounds_access_check.rs:299:fn empty_requirements_create_a_pipeline_without_capabilities() {
crates/core/tests/out_of_bounds_access_check.rs:314:fn default_body_does_not_silently_drop_non_empty_requirements() {
crates/core/tests/out_of_bounds_access_check.rs:358:fn buffer_zero_guarantee_accepts_only_zero_or_discard() {
crates/core/tests/out_of_bounds_access_check.rs:373:fn buffer_contained_guarantee_checks_the_bound() {
crates/core/tests/out_of_bounds_access_check.rs:387:fn image_zero_guarantee_checks_rgb_and_alpha() {
crates/core/tests/out_of_bounds_access_check.rs:400:fn the_two_buffer_guarantees_are_distinct() {
```

### `#[ignore]` の数

行頭の属性の行だけを数える。コマンドは `git show <base>:<ファイル> | grep -c '^ *#\[ignore'`。

| ファイル | 数 |
| -------- | -- |
| `crates/core/src/out_of_bounds_access.rs` | 0 |
| `crates/core/tests/out_of_bounds_access_rules.rs` | 0 |
| `crates/core/tests/out_of_bounds_access_check.rs` | 0 |

### 依存と unsafe の差

各段の squash そのものの差で測る。依存の差は `git show --format= <sha> -- Cargo.lock deps-approved.toml Cargo.toml | wc -l`、`crates/core/Cargo.toml` の差は `git show --format= <sha> -- crates/core/Cargo.toml | wc -l`、unsafe の差は `git show --format= -U0 <sha> -- crates` の変更行（`---`・`+++` を除く）のうち `unsafe` を含む行の数。

| 段 | squash | 依存の差（行） | `crates/core/Cargo.toml` の差（行） | unsafe の差（行） |
| -- | ------ | -------------- | ------------------------------------ | ----------------- |
| 2/6 | `f568df7e` | 0 | 0 | 0 |
| 3/6 | `bde984dc` | 0 | 0 | 0 |
| 4/6 | `0f9f24d5` | 0 | 12 | 0 |
| 5/6 | `dfe1a570` | 0 | 0 | 0 |

4/6 の `crates/core/Cargo.toml` の差は `[[test]]` の項目 `out_of_bounds_access_rules` だけで、依存の行は無い。

### CI の run

5/6 のマージを含む main の push の run は `49868165127`（head は `dfe1a570eb51667a4119f75d8117bec2d60aa31b`）。

## 鍵が問う内容

| 定数 | 問う内容 |
| ---- | -------- |
| `OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED` | バッファの範囲を超えるアクセスが、そのバッファに結び付いたメモリの範囲に収まるかを問う鍵。 |
| `OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO` | 束縛した範囲を超えるバッファの読み出しが 0 を返し、書き込みが捨てられるかを問う鍵。 |
| `OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO` | 画像の範囲を超える読み出しが、RGB は 0、A は 0 か 1 になるかを問う鍵。 |
| `OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING` | 資源を結び付けない束縛を device が許すかを問う鍵。 |
| `OUT_OF_BOUNDS_ACCESS_PER_PIPELINE` | パイプライン単位の要求を受け付けるかを問う鍵。 |

## Vulkan の背後実装が有効にする守りと鍵の値（TASK-1587）

`crates/contract` の Vulkan の背後実装（`backend_vulkan.rs`）は、device を作るとき、物理 device が対応する次の 2 つの機能を有効にする。

| 機能 | 有効にする条件 | 鍵 |
| ---- | -------------- | -- |
| `robustBufferAccess` | 物理 device が対応する | `OUT_OF_BOUNDS_ACCESS_BUFFER_CONTAINED` |
| `robustImageAccess` | 実効の版が 1.3 以上なら機能が真。1.1 以上 1.3 未満なら拡張 `VK_EXT_image_robustness` が一覧にあり機能が真。1.1 未満は読まない | `OUT_OF_BOUNDS_ACCESS_IMAGE_ZERO` |

2 つの鍵の値:

| 状態 | `level` | `unsupported_reason` | `evidence` |
| ---- | ------- | -------------------- | ---------- |
| 有効にした | `S2` | なし | `RuntimeApi` |
| 物理 device が対応しない | `Unsupported` | `NotSupported` | `RuntimeApi` |
| 読んでいない | `S0` | なし | なし |

- `OUT_OF_BOUNDS_ACCESS_BUFFER_ZERO`・`OUT_OF_BOUNDS_ACCESS_EMPTY_BINDING`・`OUT_OF_BOUNDS_ACCESS_PER_PIPELINE` は、表に行の無い鍵の値（`UNLISTED_FEATURE_QUERY`）を返す
- 2 つの守りは、束縛を通さず、アドレスを直接使うアクセスには及ばない

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --all-features out_of_bounds
cargo test -p fandhe-silicon-contract --all-features image_robustness
```

Vulkan の device の要る試験は `out_of_bounds_keys_of_an_opened_device_are_read_and_follow_the_rules`（`#[ignore]`）。

## Metal の背後実装の鍵の値（TASK-1590）

`crates/contract` の Metal の背後実装（`backend_metal.rs`）は、5 つの鍵のどれにも、範囲外のアクセスの結果を約束しない値を返す。

| 鍵 | `level` | `unsupported_reason` | `evidence` |
| -- | ------- | -------------------- | ---------- |
| `OUT_OF_BOUNDS_ACCESS_KEYS` の 5 件 | `Unsupported` | `NoApi` | なし |

- 値は `metal_out_of_bounds_query` が決める。捕捉した能力の値・probe の結果・device の持ち方によらない
- 規定の階の要求は通り、それより強い階の要求は `CapabilityInsufficient`（`actual` は `Unsupported`）で断られる
- カーネルのアクセスがバッファや画像の範囲に収まることは、この値からは言えない

| 試験 | 確かめること |
| ---- | ------------ |
| `out_of_bounds_keys_are_no_api_for_every_capture_and_probe` | 捕捉の値 5 通りと probe の結果 3 通りのどれでも、5 つの鍵が上の表の値 |
| `out_of_bounds_query_answers_only_its_own_keys` | 鍵の一覧のほかの鍵には値を返さない |
| `out_of_bounds_tiers_above_the_baseline_are_refused` | 鍵の値の規則を守ること、強い階の要求が断られること |
| `out_of_bounds_keys_of_an_opened_device_are_no_api`（`#[ignore]`。Metal の device が要る） | `ProductIndependent` と `Shared` の device が、上の表の値を答える。問合せだけで、投入はしない |

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal --lib out_of_bounds
```

macOS 以外では 8 件が通り、macOS では 8 件が通って 2 件が ignored になる（下の節の試験を含む）。

## 束縛の始まりより前のアクセスの試験（TASK-1590）

`out_of_bounds_before_the_binding_start_is_observed_in_one_allocation`（`#[ignore]`。Metal の device が要る）は、束縛の始まりより前の語を読み書きするカーネルを流し、結果の種類を 1 行で標準出力に出す。

| 項目 | 形 |
| ---- | -- |
| 触るメモリ | 試験が確保した 16 語のバッファ 1 つの中だけ。束縛の offset は 16 バイト。束縛の始まりは、先頭から 4 語を飛ばした位置（番号 4） |
| カーネル | 1 スレッド。添字は符号つきの定数だけで、`p[-1]` を読んで `p[1]` へ写し、`p[-2]` へ書き、最後に `p[2]` へ印を書く |
| 先に確かめること | 束縛の中だけに書くカーネルを同じ offset で流し、書いた語が、先頭から 4 語を飛ばした位置（番号 4）の語であること |
| 出力の `read` | `Stored`（その語の値）・`Zero`（0）・`Other` |
| 出力の `write` | `Stored`（書いた値が入った）・`Discarded`（その語は変わらない）・`Other` |
| 合否 | 投入の完了・触らない語・前後に確保した別のバッファ 2 つが変わらないこと・5 つの鍵が上の表の値であること。`read` と `write` の種類は使わない |
| 流す前の拒否 | 環境に `MTL_SHADER_VALIDATION` か `MTL_DEBUG_LAYER` で始まる名前があれば、値によらず device に触る前に失敗する |

- 鍵の値は、この試験の出力によらない
- バッファの外へのアクセスと、画像の範囲外のアクセスは、この試験では流さない

| device の要らない試験（`mod out_of_bounds_observation`） | 確かめること |
| ---- | ------------ |
| `every_index_in_the_kernel_source_stays_inside_the_allocation` | ソースの添字が全部定数で、offset と合わせた語がバッファの中 |
| `a_layout_that_leaves_the_allocation_or_overlaps_is_refused` | 触る語がバッファを出る並びと、重なる並びを断る |
| `the_binding_start_check_accepts_only_the_planned_word` | 束縛の始まりの照らし |
| `the_observation_separates_outcomes_and_refuses_other_changes` | 結果の種類の分け方と、触らない語の変化を断ること |
| `a_validation_layer_variable_is_refused_with_a_fixed_message` | 環境変数の名前の照らしと固定の文言 |

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal --lib out_of_bounds_before -- --ignored --nocapture
```

## Metal の鍵の値の確かめ（TASK-1590 の 2/2）

TASK-1590 の 1/2 が足したものを引いた出力を置く。時点のコミット（`git rev-parse origin/main`）は `befde64cbf0e1e988c133c1bb0fbc6ec6e82c7d0` で、1/2 の squash と同じ。記録の正は private spec 側の記録に従う（ポインタのみ）。

### 宣言の所在

```sh
git grep -n -E 'fn (metal_out_of_bounds_query|out_of_bounds_keys_are_no_api_for_every_capture_and_probe|out_of_bounds_query_answers_only_its_own_keys|out_of_bounds_tiers_above_the_baseline_are_refused|out_of_bounds_keys_of_an_opened_device_are_no_api)\(' befde64c -- crates/contract/src/backend_metal.rs
```

```text
befde64c:crates/contract/src/backend_metal.rs:9890:fn metal_out_of_bounds_query(feature: FeatureId) -> Option<CapabilityQuery> {
befde64c:crates/contract/src/backend_metal.rs:10315:    fn out_of_bounds_keys_are_no_api_for_every_capture_and_probe() {
befde64c:crates/contract/src/backend_metal.rs:10350:    fn out_of_bounds_query_answers_only_its_own_keys() {
befde64c:crates/contract/src/backend_metal.rs:10363:    fn out_of_bounds_tiers_above_the_baseline_are_refused() {
befde64c:crates/contract/src/backend_metal.rs:41175:        fn out_of_bounds_keys_of_an_opened_device_are_no_api() {
```

### 試験の結果

Linux で流した。

```sh
cargo test -p fandhe-silicon-contract --no-default-features --features backend-metal --lib out_of_bounds
```

```text
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 519 filtered out; finished in 0.01s
```

### 1/2 の差の範囲

次のコマンドの出力は空（件数の試験・`Cargo.lock`・`deps-approved.toml` の差は無い）。

```sh
git diff --stat befde64c^ befde64c -- ':(glob)crates/contract/tests/backend_metal_*_count.rs' Cargo.lock deps-approved.toml
```

変わったファイル。

```sh
git diff --name-only befde64c^ befde64c
```

```text
README.md
crates/contract/src/backend_metal.rs
docs/out-of-bounds-access.md
docs/repo-structure/docs-contract-types.md
```

### CI の run

1/2 の squash を祖先に持つ main の push の CI の run `51767439626`。

```sh
gh run view 51767439626 --json conclusion,headSha
```

```text
{"conclusion":"success","headSha":"c846740bf2403fbde15b8e4241799b369813b0a6"}
```

### 流していない試験

`out_of_bounds_keys_of_an_opened_device_are_no_api`（`#[ignore]`）は、この節では流していない。

## CUDA の背後実装の鍵の値（TASK-1591）

`crates/contract` の CUDA の背後実装（`backend_cuda.rs` の `cuda_capability_of`）は、5 つの鍵のどれにも次の値を返す。device を作る時点で捕捉した値と probe の結果は読まない。

| `level` | `unsupported_reason` | `evidence` |
| ------- | -------------------- | ---------- |
| `Unsupported` | `NoApi` | なし |

- 鍵ごとの表（`query_entries`）は、鍵の単位が同じ値で、要素を持たない
- 既定より強い階を求める要求は、`OutOfBoundsTierInputs::check` と `create_pipeline_with_requirements` で `CapabilityInsufficient` になる。`actual` は `Unsupported`
- この値は、束縛した範囲を超えるアクセスの結果を約束しない

### 試験

| 試験 | 確かめること |
| ---- | ------------ |
| `out_of_bounds_query_tests::the_five_keys_are_the_whole_list_and_outside_the_tables` | 5 つの鍵が `OUT_OF_BOUNDS_ACCESS_KEYS` の全部で、CUDA の能力の表と probe の表に行が無い |
| `out_of_bounds_query_tests::the_five_keys_have_no_api_for_every_capture_and_probe` | compute capability 6 値 × ホストメモリのマップの可否 3 値 × probe の結果 3 通りの 54 通りで、`query_ex`・`query`・`query_entries` が上の値 |
| `out_of_bounds_query_tests::a_tier_above_the_baseline_is_a_capability_shortage` | 同じ 54 通りで、`check_out_of_bounds_access_rules` が `Ok`。パイプラインかステージの下限でバッファか画像の強い階を求めると、その階の鍵の `CapabilityInsufficient` |
| `out_of_bounds_query_tests::ids_next_to_the_five_keys_stay_unlisted` | 名前の近い 4 つの ID は、表に行の無い鍵の値（`UNLISTED_FEATURE_QUERY`） |
| `out_of_bounds_query_device_tests::the_five_keys_and_a_stronger_tier_over_the_device` | `#[ignore]`。開いた device で 5 つの鍵が上の値。強い階の要求を渡したパイプラインの作成は `CapabilityInsufficient` で、要求を渡さなければ作れる。カーネルは走らせない |

### 確かめ方

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib out_of_bounds_query
```

`4 passed; 0 failed; 1 ignored`。CUDA の device のある環境では、device の要る試験を次で流す。

```sh
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::out_of_bounds_query_device_tests -- --ignored --nocapture
```

## CUDA の鍵の値の確かめ（TASK-1591 の 4/4）

2/4 の squash（`cb73ab15`）が変えたファイル。`Cargo.lock`・`deps-approved.toml`・`crates/contract/tests/` の差は無く、`crates/` の足した行に `unsafe` は無い。

```sh
git diff --name-only cb73ab15^ cb73ab15
```

```text
README.md
crates/contract/src/backend_cuda.rs
docs/out-of-bounds-access.md
docs/repo-structure/docs-contract-types.md
```

`cb73ab15` を祖先に持つ main の push の CI の run `52289772010` は `success`（`headSha` は `7ee74c80`）。

`#[ignore]` の `the_five_keys_and_a_stronger_tier_over_the_device` は、この節では流していない。
