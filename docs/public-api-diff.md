# 公開 API の差分の道具（TASK-17）の所在と現状の事実

同じ crate の 2 つの版（比較基準の版と新しい版）の rustdoc の JSON から、公開 API の差分（足された項目・消えた項目）を機械で出す道具について、本リポのスクリプトと回帰テストから説明できる振る舞いと、比べる 2 つの JSON の作り方を記録する。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-17。ポインタのみ）。spec の本文・決定の内容は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
道具の出力を spec 側でどう使うかは、private spec 側の記録に従う（ポインタのみ）。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 道具 | `scripts/public-api-diff.sh`（bash + `python3 -I`、Python 3.8 以上の標準ライブラリのみ）。比べる JSON のパスの引数が要るので make ターゲットは持たない | `scripts/public-api-diff.sh` |
| 回帰テスト | `scripts/test-public-api-diff.sh`。入口は `make test-public-api-diff`。合成 JSON（ダミーの名前）だけで動き、cargo・ネットワーク・`docs/spec` の取得は要らない | `scripts/test-public-api-diff.sh` |
| CI | `ci.yml` の `test-hooks` ジョブが回帰テストを呼ぶ。道具の本体は呼ばない | `.github/workflows/ci.yml` |
| 入力の扱い | 読むだけ。ファイルを作らず、ネットワークを使わない | ケース `creates_no_files` |
| 依存 | 外部依存を足していない | `Cargo.lock` |

## 道具の流し方

```bash
scripts/public-api-diff.sh [--signatures] <比較基準の JSON> <新しい版の JSON>
```

引数の順を逆にすると、added と removed が入れ替わる。

終了コード:

| コード | 意味 |
| ------ | ---- |
| 0 | 差分なし |
| 1 | 差分あり（足された項目か消えた項目が 1 件以上。`--signatures` では `changed:` も数える） |
| 2 | 誤用・前提の不足・JSON を読み切れない・想定外の例外（成功扱いにしない） |

出力:

- 標準出力（終了コード 0 と 1）: 鍵で並べた決定的な行。`removed:` → `added:` → `summary:` の順。0 のときは続けて `ok:`。行の形の例（ダミーの名前）は `added: kind=function path=dummy::g`
- 標準エラー: 終了コード 1 で `DIFFERENT:`、2 で `error:`（誤用は `usage:`）
- 突き合わせの鍵は (kind, path)。id は版をまたいで安定しないので比べない。同じ path で kind が変わった項目は「消えた + 足された」
- path・kind の想定外の文字は `?` に置き換えて出す。引数のファイルパス・ホストの絶対パス・環境変数の値は出さない
- 入力の値はシェルに渡さず、`python3 -I` の中だけで扱う

数える項目と前提の規則は、スクリプトの先頭コメントの D1〜D6 を正とする（本書には写さない）。

### 比べないもの

`--signatures` を付けないときに比べないもの。付けたときは「シグネチャまで比べる（TASK-1519）」の節を見る。

- シグネチャ・型の変化
- impl の下にだけ在るメソッド・フィールド・関連定数
- 再公開（use）の別名
- doc の文言
- target 違いの API（wasm32 など）

## シグネチャまで比べる（TASK-1519）

`--signatures` を付けると、項目の有無に加えて、次を比べる。付けないときの動きと出力は変わらない。
記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1519。ポインタのみ）。

| 比べるもの | 出方 |
| ---------- | ---- |
| 関数・method の引数の型・返しの型・型引数・`const`・`unsafe`・`async`・ABI | `changed: kind=function path=<パス> parts=sig,generics,header` のうち変わった部分 |
| 公開のフィールド・variant・関連定数・関連型の有無と型、非公開のフィールドの有無 | `removed:` / `added:`、または `changed:` |
| trait の項目の有無と、既定の実装の有無 | `removed:` / `added:`、または `changed: … parts=provided` |
| trait の実装に書かれた method の引数の型・返しの型・型引数と境界・`const`・`unsafe`・`async`・ABI（trait の宣言より狭い型や緩い境界で書いた実装の変化を含む） | `changed: kind=impl path=<型>:<trait> parts=sig,generics,header` のうち変わった部分。実装には書かれた method だけが出るので、既定の実装を持つ method の上書きを足す・外すだけでも 3 つとも出る |
| trait の実装に書かれた関連定数の型（値は比べない） | `changed: kind=impl path=<型>:<trait> parts=assoc_consts`。既定値を持つ関連定数の上書きを足す・外すだけでも出る |
| trait の実装の有無（`Send`・`Sync` などの auto trait を含む） | `kind=impl path=<型>:<trait>`。実装の型引数・lifetime の名前は、現れた順の印（`#0`・`'#1`）にする |
| method のレシーバが `self` かどうか | `changed: … parts=sig` |
| `#[target_feature]` の有無と機能名（並びは比べない。trait の実装の method を含む） | `changed: … parts=target_feature`（trait の実装の method は `kind=impl` に出る） |
| `#[no_mangle]` の有無と `#[export_name]` の値（trait の実装の method を含む） | `changed: … parts=symbol`（trait の実装の method は `kind=impl` に出る） |
| enum の variant の宣言順、`repr(C)` か整数の `repr` を持つ型の名前つきフィールドの宣言順 | `changed: … parts=order` |
| `#[non_exhaustive]`・`repr`・`#[deprecated]`（module と crate のルートを含む）の有無、定数の型、型の別名、macro の形 | `changed:` |

- 鍵は、利用者が書ける公開のパス。再公開は、その名前で展開する。glob の再公開の名前は、同じ module の直接の項目か単独の再公開が同じ名前空間で持つときは数えない。同じ module の複数の glob が同じ名前空間の同じ名前で別の参照先を持ち込むときは、曖昧で使えないので数えない（同じ参照先なら数える）。非公開の module の間の移動と、id の付け替えは差分にしない
- 型に公開のパスが複数あるときは、もう一方の版にもあるパスを使う。短い再公開を足しただけでは `added:` だけが出る
- 公開のパスを持たない trait・型の別名・公開の trait を実装するだけの型は、非公開の module のパスを含まない名前にする。同じ名前が 2 つ以上あるときはパスのままなので、移動が差分に出る（実装の鍵なら `removed:` と `added:`）
- 公開の項目の型（返しの型・フィールド・関連型など）から届く、公開のパスを持たない型の別名は、JSON に出る中身を `<crate>::(unexported)::<名前>` の下で比べる。両方の版で届くものだけを比べ、片方だけのものは、届く元の項目の差として出る
- `changed:` は、同じ種別と同じパスの項目の中身が変わったときに出る。同じ鍵の項目が 2 つ以上あるときは `parts=multiple`
- `summary:` の行に `changed=<n>` と `mode=signatures` が付く。終了コードの意味は同じで、`changed:` が 1 件でもあれば 1
- 比べないもの: 引数の名前（レシーバの `self` かどうかは比べる）、定数の値、doc の文言、`#[must_use]` などの助言の属性、target 違いの API、型に当たる blanket impl、JSON に出ない項目（`#[doc(hidden)]` など）と非公開のフィールドとの前後関係、`#[link_section]`
- 公開の型の別名が、公開のパスを持たない crate 内の型を指すときと、公開の項目の型・境界（実装の境界を含む）から公開のパスを持たない crate 内の struct・enum・union・trait へ届くとき（JSON の `paths` にだけ在って `index` に無いものを含む）は、終了コード 2。rustdoc の JSON には比べる実装が出ないので、method や trait の実装の消失や変化を比べられない
- 例外は、trait の親 trait（supertrait。trait の `bounds` に直接並ぶ trait）。公開のパスを持たなくても、定義が `index` にあれば止めず、中身を `<crate>::(unexported)::<名前>` の下で比べる（親 trait の実装を失った型は子の trait の実装も持てず、子の実装の消失は差分に出る）。親 trait の型引数の中と、ほかの位置は終了コード 2
- 辿る id が `index` にも `paths` にも無いときも終了コード 2。trait の実装の関連型の先だけは比べずに通す（マクロの生成する型がこの形になる）ので、その型の中身の変化は差分に出ない
- 複数の glob の衝突は、候補が JSON に出るときだけ分かる。非公開の module の glob どうしが衝突すると、rustdoc の JSON に片方の型が出ないことがあり、そのパスの消失は差分に出ない
- `dyn Trait` 向けの固有の実装（`impl dyn Tr { … }`）と、crate の struct・enum を含まない `dyn Trait` 向けの外部 trait の実装（`impl From<u8> for Box<dyn Tr>` など）は、rustdoc の JSON に出ないので差分にも出ない
- 型引数・lifetime の名前だけの変更も `changed:` に出る
- API が変わらない書き方だけの変更でも `changed:` に出る形がある。`-> S` を `-> Self` にする（`parts=sig`）、`<T: Copy>` を `where T: Copy` にする（`parts=generics`）、明示した lifetime を省略にする（`parts=generics,sig`）
- 引数位置の `impl Trait` は trait の境界で比べる（書き方と、`+` の順は比べない）
- const 引数の式は JSON にソースの文字列しか無いのでそろえず、式の書き方だけの変更も差分に出る。逆に、名前つきの定数を使う式は、定数の値が変わっても式の字が同じなら差分に出ない。rustdoc が式を `{ _ }` に省いて値も出さない形が公開の項目にあると、終了コード 2
- 互換かどうかは判定しない。`added:` でも、trait の既定の実装の無い項目や、`#[non_exhaustive]` の無い enum の variant のように、利用者のコードが通らなくなるものがある

規則は、スクリプトの先頭コメントの S1〜S6 を正とする。

## 比べる 2 つの JSON の作り方

2 本とも、worktree のルートから `--manifest-path` で `cargo rustdoc` を流す。

共通の前提:

- ルートから流す。rustup は作業ディレクトリの `rust-toolchain.toml` で toolchain を選ぶので、リポの外で流すと別の toolchain になりうる。toolchain が食い違うと `format_version` が食い違い、道具は終了コード 2 で止まる（ケース `format_version_mismatch`）
- `RUSTC_BOOTSTRAP=1` は、その 1 つの `cargo rustdoc` の呼び出しにだけ付ける（`export` しない）
- `--target-dir` は `mktemp -d` の一時ディレクトリにし、製品の `target/` や `baseline-wgpu/target/` と共有しない
- `--document-private-items` を付けない（付けると道具は終了コード 2 で止まる。ケース `includes_private_true`）
- 2 本の feature の組は揃える。食い違いは誤りではなく added / removed として出るので、道具では気付けない。比較基準は `baseline-wgpu/crates/smoke/Cargo.toml` の宣言どおり wgpu の既定の feature
- target は native だけ

比較基準の版（`baseline-wgpu/Cargo.lock` のまま作る。版の記録は [baseline-wgpu](baseline-wgpu.md)）:

```bash
RUSTC_BOOTSTRAP=1 cargo rustdoc --locked --manifest-path baseline-wgpu/Cargo.toml \
  -p wgpu --lib --target-dir "<一時ディレクトリ A>" \
  -- -Z unstable-options --output-format json
```

出力は `<一時ディレクトリ A>/doc/wgpu.json`。

新しい版:

1. `mktemp -d` で使い捨ての workspace を作る。`[workspace]` を持つ `Cargo.toml` 1 つと空の `src/lib.rs` で、依存は `wgpu = "=<新しい版>"`（feature は比較基準と同じ既定）
2. 使い捨ての workspace にはロックファイルが無く、`--locked` 付きの `cargo rustdoc` は生成を拒否される。先に `cargo generate-lockfile --manifest-path <使い捨ての workspace>/Cargo.toml` で作る（ロックファイルは使い捨ての workspace の中にだけできる）
3. 比較基準と同じ呼び出し（`--locked` 付き）を、`--manifest-path <使い捨ての workspace>/Cargo.toml` と別の一時ディレクトリ B で流す。出力は `<一時ディレクトリ B>/doc/wgpu.json`
4. 新しい版の取得（手順 2 のロックファイルの生成）だけがネットワークを使う
5. `git status` で、製品の workspace・`baseline-wgpu/`・どの `Cargo.lock` も変わっていないことを確かめる

比較基準の版の固定（`wgpu = "=30.0.1"`・`baseline-wgpu/Cargo.lock`）を変えるのは、依存の承認の流れ（[dependency-policy](../.claude/rules/dependency-policy.md)）を経るときだけで、この手順では変えない。
新しい版の値は本書に書かない。使い終えた一時ディレクトリと使い捨ての workspace は消す。

## 振る舞いとテストの対応

テストは `make test-public-api-diff` のケース名（`scripts/test-public-api-diff.sh`）。判定は終了コード + 標準出力と標準エラーの部分一致で、全ケース共通で引数のパスが出力に出ないことも確かめる。
前節の JSON の作り方は回帰テストを持たない手順なので、この表には含めない。

| 振る舞い | ケース |
| -------- | ------ |
| id を付け替えても・並びを入れ替えても差分なし | `same`・`renumbered`・`renumbered_rev` |
| 非公開・restricted・外部 crate・index に無い id は数えない | `private_added`・`restricted_added`・`external_added`・`path_unindexed_added` |
| 足された項目・消えた項目があれば 1 で終わる | `added`・`removed`・`added_and_removed` |
| kind の変化は「消えた + 足された」 | `kind_changed` |
| 引数の順を逆にすると added と removed が入れ替わる | `added_reversed` |
| 出力の順が決定的 | `output_order` |
| 制御文字は `?` に置き換える | `sanitized_path` |
| `--signatures`: id・非公開の module・引数の名前・境界の順・定数の値・非公開の method・blanket impl の違いは差分なし | `sig_same`・`sig_renumbered`・`sig_private_move`・`sig_param_renamed`・`sig_bounds_reordered`・`sig_const_value`・`sig_hidden_changed`・`sig_blanket_dropped` |
| `--signatures`: シグネチャ・定数の型の変化 | `sig_param_type`・`sig_return_arg`・`sig_now_unsafe`・`sig_const_type` |
| 付けないときは、シグネチャの変化を差分なしにする | `default_ignores_signatures` |
| `--signatures`: method・フィールド・variant の変化 | `sig_method_gone`・`sig_method_type`・`sig_field_gone`・`sig_field_private`・`sig_field_type`・`sig_non_exhaustive`・`sig_variant_added`・`sig_variant_shape` |
| `--signatures`: `#[target_feature]` の付け外しは `changed:`、機能名の並びの違いは差分なし | `sig_target_feature_added`・`sig_target_feature_removed`・`sig_target_feature_reordered` |
| `--signatures`: `no_mangle`・`export_name` の付け外しと値の変更は `changed:`。`link_section` は差分なし | `sig_no_mangle_added`・`sig_no_mangle_removed`・`sig_export_name_added`・`sig_export_name_changed`・`sig_impl_method_export_name`・`sig_no_mangle_as_export_name`・`sig_no_mangle_beside_export_name`・`sig_link_section` |
| `--signatures`: variant と `repr(C)` のフィールドの並べ替えは `changed:`、`repr` の無いフィールドの並べ替えは差分なし | `sig_variant_reordered`・`sig_glob_enum_reordered`・`sig_repr_c_fields_reordered`・`sig_repr_c_variant_fields_reordered`・`sig_plain_fields_reordered`・`sig_plain_variant_fields_reordered` |
| `--signatures`: trait の実装の method の返しの型・境界・型引数の名前・`unsafe` の変化と、上書きの付け外しは、実装の `changed:` | `sig_impl_method_return`・`sig_impl_method_bound_added`・`sig_impl_method_param_renamed`・`sig_impl_method_unsafe`・`sig_impl_method_override_added`・`sig_impl_method_override_removed` |
| `--signatures`: trait の実装の method の `#[target_feature]` の付け外しは、実装の `changed:`。機能名の並びの違いは差分なし | `sig_impl_method_target_feature_added`・`sig_impl_method_target_feature_removed`・`sig_impl_method_target_feature_reordered` |
| `--signatures`: trait の実装の関連定数の型の変化は、実装の `changed:`。値だけの違いは差分なし | `sig_impl_assoc_const_type`・`sig_impl_assoc_const_value` |
| `--signatures`: レシーバの `self` が普通の引数になると `changed:` | `sig_receiver_lost`・`sig_trait_receiver_lost` |
| `--signatures`: 実装の型引数・lifetime の名前だけの変更は、実装の `changed:`。型引数の当て方が違う実装は別の鍵 | `sig_impl_param_renamed`・`sig_impl_lifetime_renamed`・`sig_impl_const_renamed`・`sig_impl_param_moved` |
| `--signatures`: 式の字が同じ const 引数は、定数の値が変わっても差分なし | `sig_const_expr_same_text` |
| `--signatures`: trait の項目と実装の変化 | `sig_trait_required`・`sig_trait_default_gone`・`sig_impl_gone`・`sig_auto_gone`・`sig_auto_negative` |
| `--signatures`: 再公開の名前・有無・外部 crate・自分を含む module への glob | `sig_reexport_renamed`・`sig_reexport_gone`・`sig_reexport_external`・`sig_glob_cycle` |
| `--signatures`: 短い再公開を足すだけ・外すだけは `added:` / `removed:` だけ | `sig_short_reexport_added`・`sig_short_reexport_removed` |
| `--signatures`: 公開の項目の型から、公開のパスを持たない struct・enum・union へ届くと 2（片方の版だけで届くときも同じ） | `sig_hidden_type_moved`・`sig_hidden_same_name_moved`・`sig_hidden_type_content`・`sig_hidden_type_field_gone`・`sig_hidden_nested_type`・`sig_hidden_old_only`・`sig_hidden_new_only`・`sig_hidden_enum`・`sig_hidden_union`・`sig_hidden_impl_arg`・`sig_hidden_unindexed`・`sig_hidden_returned_same` |
| `--signatures`: 公開の項目の型・境界から、公開のパスを持たない trait へ届くと 2（実装の境界・`paths` にだけ在る trait を含む） | `sig_hidden_trait_method_gone`・`sig_hidden_trait_bound`・`sig_hidden_trait_unindexed`・`sig_hidden_impl_bound`・`sig_hidden_trait_impl_bound` |
| `--signatures`: 公開のパスを持たない親 trait は止めず、差分が無ければ 0、method の消失は `removed:` | `sig_hidden_super_trait`・`sig_hidden_super_trait_method_gone` |
| `--signatures`: 親 trait の型引数に公開のパスを持たない型があると 2 | `sig_hidden_super_trait_arg` |
| `--signatures`: どこにも無い id は 2、trait の実装の関連型の先だけは通す | `sig_unknown_return`・`sig_unknown_assoc_type` |
| `--signatures`: 公開のパスを持たない型の別名の中身の変化は `changed:` | `sig_hidden_alias_changed` |
| `--signatures`: 公開の項目の型に現れない型の移動は差分なし。同じ名前が 2 つ以上なら移動は差分 | `sig_hidden_implementor_moved`・`sig_hidden_same_implementor_moved` |
| `--signatures`: 生ポインタ・`dyn`・リテラルの const 引数を含む実装の鍵は、型の書き方で出す | `sig_impl_readable_key` |
| `--signatures`: module と enum の glob の再公開は展開する | `sig_glob_module`・`sig_glob_enum` |
| `--signatures`: glob の名前は、同じ名前空間の直接の項目・単独の再公開に隠れる（隠れて公開のパスが無くなった型が返れば 2） | `sig_shadow_return_moved`・`sig_shadow_hidden_content`・`sig_shadow_namespace`・`sig_shadow_single` |
| `--signatures`: 複数の glob の同じ名前は、別の参照先なら `removed:`、同じ参照先なら差分なし | `sig_glob_ambiguous`・`sig_glob_ambiguous_nested`・`sig_glob_diamond` |
| `--signatures`: 型の別名が公開のパスを持たない型を指すと 2。公開の型・外部の型の別名は比べる | `sig_alias_hidden`・`sig_alias_chain_hidden`・`sig_alias_public`・`sig_alias_external` |
| `--signatures`: module と crate のルートの `#[deprecated]` の有無（公開の項目がルートの他に無ければ 2） | `sig_module_deprecated`・`sig_module_undeprecated`・`sig_root_deprecated`・`sig_root_undeprecated`・`sig_root_only` |
| `--signatures`: 引数位置の `impl Trait` の移動・短い書き方・境界の順は差分なし。trait の変更は `changed:` | `sig_impl_trait_moved`・`sig_impl_trait_short`・`sig_impl_trait_reordered`・`sig_impl_trait_changed` |
| `--signatures`: `{ _ }` に省かれた値の無い const 引数は 2 | `sig_const_elided` |
| 1 本目の誤りは、2 本目を読む前に出る | `first_input_checked_first` |
| `--signatures`: 読み切れない JSON・誤用は 2 | `sig_dangling`・`sig_no_sig`・`sig_two_inner`・`sig_format_version_mismatch`・`sig_args_one`・`sig_abbreviated_option` |
| format_version・root の crate 名の食い違いは 2 で終わる | `format_version_mismatch`・`format_version_mismatch_rev`・`root_name_mismatch` |
| includes_private が true なら 2 で終わる | `includes_private_true`・`includes_private_true_first` |
| 形の崩れた JSON は 2 で終わる | `format_version_string`・`not_object`・`missing_index`・`missing_root`・`malformed_paths_entry`・`malformed_paths_path`・`malformed_paths_crate_id`・`root_without_name`・`root_foreign_crate` |
| 公開項目が 0 件なら 2 で終わる | `no_public_items`・`no_public_items_first` |
| 読めない入力は 2 で終わる | `notjson`・`notjson_first`・`badutf8`・`deep_nesting`・`missing_file`・`directory_as_input` |
| 誤用は 2 で終わる（未知のオプションの語を出さない） | `args_none`・`args_one`・`args_three`・`unknown_option` |
| ファイルを作らない | `creates_no_files` |

## 確かめ方

worktree のルートで実行する。

| 確かめること | コマンド |
| ------------ | -------- |
| 回帰テストが通る | `make test-public-api-diff` |
| CI で回帰テストが通る | `test-hooks` ジョブのログで `make test-public-api-diff` の step を見る |
| 2 本の JSON での実行 | 前節の手順で作った 2 本を `scripts/public-api-diff.sh` に渡し、終了コードと行を見る |
| 文書と編集ファイルの書式 | `make check` |

## 完了の条件の確かめ（5/5）

5/5（#70）で記録した。本リポで観測できる事実だけを書く（ポインタ: `docs/spec/05-tasks.md` の TASK-17）。
結果は GPU の実機なしで、末尾の base で実行した値。件数は実測。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| A1 | 差分の道具の回帰テスト | `make test-public-api-diff` | 終了コード 0・`passed=41 failed=0` |
| A2 | 一覧の検査の回帰テスト（追随分の取り込みを含む） | `make test-inventory-trace-check` | 終了コード 0・`passed: 84, failed: 0` |
| A3 | main の CI の `deny` ジョブ | main の CI（`35f4b1e` の push run）の `make deny (cargo-deny)` ジョブの step | `make test-public-api-diff`・`make test-inventory-trace-check` とも conclusion は success |
| D | 品質ゲート | `make check`・`make verify`・`make deny`・`make deps-check`・`make ci-frame-check`・`make test-ci-frame-check` | すべて終了コード 0 |

実物の入力で流す `make inventory-trace-check` は、`docs/spec` の取得が要るため、この表に含めない。

完了の条件の正は private spec 側の記録に従う（ポインタのみ。`docs/spec/05-tasks.md` の TASK-17）。

### 再実行の契機

- `scripts/public-api-diff.sh`・`scripts/test-public-api-diff.sh`・`scripts/inventory-trace-check.sh`・`scripts/test-inventory-trace-check.sh` を変えたとき
- CI の `test-hooks` ジョブの手順を変えたとき
- `docs/spec` の gitlink を進めたとき

確かめた base は `35f4b1e`、`docs/spec` の gitlink は `ebb315c`。

## 関連

- [public-api-wgpu-check](public-api-wgpu-check.md)・[ci-device-free-jobs](ci-device-free-jobs.md)
- [baseline-wgpu](baseline-wgpu.md)・[wgpu-baseline-record](wgpu-baseline-record.md)
- [spec-confidentiality](../.claude/rules/spec-confidentiality.md)・[dependency-policy](../.claude/rules/dependency-policy.md)
