# WGSL のソースの解析（TASK-1617）の所在と本リポの現状

TASK-1617 の作業を進めるにあたり、記録の所在と本リポの現状の事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。
本書の事実はすべて、本リポのコードと下の「確かめ方」のコマンドの出力から書いている。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-1617。ポインタのみ）。
内容・理由・経緯は本書に置かない。

本書に関わる既存の物。

| 物 | 場所 | 文書 |
| -- | ---- | ---- |
| 成果物の入力の型 `PipelineInput` | `crates/core/src/execution.rs` | [artifact-input-types](artifact-input-types.md) |
| 診断の型と位置の基準 | `crates/core/src/compile_diagnostic.rs` | [compile-diagnostics](compile-diagnostics.md) |
| エラーの型 | `crates/core/src/error.rs` | [contract-error-types](contract-error-types.md) |

## 本リポの現状

確かめ方は、リポジトリのルートで流したコマンドである。

### core の構成

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 条件なしで公開する module | `lib.rs` に `#[cfg]` なしの `pub mod` が並ぶ（`compile_diagnostic`・`error`・`execution`・`spirv` など）。数は下のコマンドの出力で数える | `grep -n -e "pub mod" -e "cfg(feature" crates/core/src/lib.rs` |
| feature の裏の module | `ext-interop`・`native-blocking-wait`・`test-support`・`fault-injection`・`artifact-inspection`・`graphics`・`wgsl` の裏に、それぞれ module がある | 同上 |
| feature | `test-support`・`fault-injection`・`native-blocking-wait`・`ext-interop`・`graphics`・`artifact-inspection`・`wgsl` の 7 つ。どれも `= []` で、`default` は無い | `crates/core/Cargo.toml` の `[features]` |
| 外部依存 | 0 件（`cargo tree` に子が出ない） | `cargo tree -p fandhe-silicon-core -e normal --depth 1` |
| unsafe | `#![forbid(unsafe_code)]` | `grep -n forbid crates/core/src/lib.rs` |
| `wgsl` の名前 | `PipelineInput::Wgsl` のほかに、`crates/core/src/wgsl/` と feature `wgsl` がある | `grep -rn -i wgsl crates/core/src crates/core/Cargo.toml` |

### 既存の型と位置の基準

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| WGSL の入力 | `PipelineInput::Wgsl { source, entry_point }`（どちらも `&str`）。`source` は WGSL のソース文字列、`entry_point` は入口の関数名 | `grep -n -A5 "Wgsl {" crates/core/src/execution.rs` |
| 診断の型 | `DiagnosticSeverity`・`DiagnosticLocation { line, column, offset, length }`（`new`）・`CompileDiagnostic`（`new`・`with_location`）・関数 `offset_of_line_column`。feature の条件なしで公開する | `grep -n -e "pub fn" -e "pub struct" -e "pub enum" crates/core/src/compile_diagnostic.rs` |
| 位置の基準 | 行・列は 1 始まり、offset は 0 始まり。列・offset・長さは UTF-8 のバイトで数える（詳細は [compile-diagnostics](compile-diagnostics.md)） | 同上 |
| 受け付けないときのエラー | `ContractError::ArtifactRejected { kind: &'static str, reason: String }`。`Display` は `artifact rejected ({kind}): {reason}`、失敗の種類は `FailureClass::Initialization` | `grep -n "ArtifactRejected" crates/core/src/error.rs` |

### 背後実装と検査

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 背後実装の `Wgsl` | Metal と CUDA の `create_pipeline` は、`Wgsl` を検証して MSL・CUDA C に変換し、それぞれの作る経路に通す（変換の口は `wgsl_translator_of`。`WgslWithOptions` は、単体試験のほかのビルドでは `Unsupported`）。両者の `compile_diagnostics` は `Wgsl` を共通の検証にかける。Vulkan は `impl ComputeOps for VulkanDevice` を持つが、`create_pipeline` の入力の分類（`backend_vulkan/compute.rs` の `classify_pipeline_input`）は `Wgsl` に `Unsupported` を返す。GL は `ComputeOps` を実装せず、`Wgsl` の照らしと変換（`backend_gl` の `pipeline_input.rs`・`device/compute_shaders.rs`・`device/compute_pipelines.rs`）を呼ぶのは試験だけ。`crates/upper`・`crates/exec` に当たりは無い | `git grep -nw Wgsl -- crates/contract crates/upper crates/exec`・`git grep -n wgsl_translator_of -- crates/contract/src`・`git grep -n "impl ComputeOps for" -- crates/contract/src` |
| 契約の crate の feature の転送 | `native-blocking-wait`・`graphics`・`ext-interop`・`test-support`・`fault-injection`・`artifact-inspection`・`wgsl` は、同名の feature を `fandhe-silicon-core/<名前>` へ転送する | `grep -n "fandhe-silicon-core/" crates/contract/Cargo.toml` |
| 公開名の検査の語 | `public-name-check.conf` と `public-api-webgpu-check.conf` が語の一覧を持つ。公開の名前はこの一覧に当たらない形にする | `cat public-name-check.conf public-api-webgpu-check.conf` |
| rustdoc の警告 | 公開アイテムの doc の欠落は `missing_docs = "warn"`（`-D warnings` で失敗する） | `grep -n -A4 "workspace.lints.rust" Cargo.toml` |
| wasm32 の型検査 | `scripts/wasm-verify.sh` が `fandhe-silicon-core` の試験を wasm32 で型検査する（feature なしと `--all-features`） | `grep -n fandhe-silicon-core scripts/wasm-verify.sh` |

## feature と位置の型（2/12）

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| feature `wgsl` | core は `wgsl = []`、契約の crate は `wgsl = ["fandhe-silicon-core/wgsl"]`。どちらも既定で無効で、`default` には入らない。`backend-*` では `backend-metal`・`backend-cuda`・`backend-gl` が含む | `grep -n wgsl crates/core/Cargo.toml crates/contract/Cargo.toml` |
| module の所在 | `crates/core/src/wgsl/mod.rs`（`pub mod ast;`・`pub mod error;`・`pub mod lexer;`・`pub mod parser;`・`pub mod span;` と、入口を `wgsl::` 直下に出す `entry.rs`）と `span.rs`。`lib.rs` で `#[cfg(feature = "wgsl")] pub mod wgsl;` | `grep -n wgsl crates/core/src/lib.rs` |
| 公開面 | `wgsl::span::Span`（`new`・`end`・`end_of_source`・`location`）と関数 `wgsl::span::line_column_of_offset`。`Span` は `#[non_exhaustive]`。字句解析の公開面（`wgsl::lexer` と `wgsl::error`）は下の「字句解析（3/12）」の節 | `grep -n "pub " crates/core/src/wgsl/span.rs` |
| 位置の基準 | [compile-diagnostics](compile-diagnostics.md) と同じ（行・列 1 始まり、offset 0 始まり、列・offset・長さは UTF-8 のバイト、`\r` は行の一部）。有効な offset では `offset_of_line_column` の逆になる | 下の試験 |
| `None` を返す入力 | `line_column_of_offset`: offset がソースの長さを超える・文字の途中・結果が `u32` に収まらない。`Span::location`: 終わりがあふれる・ソースの外・先頭か終わりが文字の途中。`Span::end_of_source`: 長さが `u32` に収まらない | 下の試験 |
| 対応する試験 | `span.rs` の `#[cfg(test)]`（空・複数行・`\r\n`・全角・往復・あふれ・数の変換の境界）と各公開アイテムの doctest | `cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::` と `cargo test -p fandhe-silicon-core --features wgsl --doc wgsl` |

## 字句解析（3/12）

`wgsl::lexer::tokenize(source: &str) -> Result<Vec<Token>, SyntaxError>` は純粋関数で、ファイル・環境変数・時刻・背後実装に触れない。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 所在 | `crates/core/src/wgsl/lexer.rs`（字句の型と `tokenize`）と `error.rs`（構文の誤りの型 `SyntaxError`） | `grep -n "pub " crates/core/src/wgsl/lexer.rs crates/core/src/wgsl/error.rs` |
| 字句の列 | 空白とコメントも字句として返す。返る範囲はソースの先頭から終わりまで隙間なく並ぶ。`Token { kind, span }` は `#[non_exhaustive]`。`text(source)` は綴り、`is_trivia()` は空白とコメントで真 | 試験 `tokens_tile_the_source`・`pseudo_random_inputs_hold_invariants` |
| 字句の種類 | `TokenKind` は `Blankspace`・`LineComment`・`BlockComment`・`Identifier`・`Number(NumberKind)`・`Symbol(Symbol)`。予約語・キーワードも `Identifier` で返す | 試験 `identifiers` |
| 空白 | U+0020・U+0009・U+000A・U+000B・U+000C・U+000D・U+0085・U+200E・U+200F・U+2028・U+2029 の 11 文字。並びは 1 つの字句にまとめる。U+00A0・U+3000 などは空白でなく不明な文字になる | 試験 `blank_characters` |
| 行コメント | `//` から、U+000A・U+000B・U+000C・U+000D・U+0085・U+2028・U+2029 の前まで（改行は次の空白の字句）。ファイルの終わりでも閉じる。診断の行の数え方は `\n` だけで変わらない | 試験 `line_comments` |
| ブロックコメント | `/*` から `*/` まで。入れ子を数え、外側の `*/` で閉じる。深さは再帰でなくカウンタで数える。`/*/` は閉じない形 | 試験 `block_comments`・`deep_nesting_does_not_overflow_stack` |
| 識別子 | 先頭は `_` か XID_Start、続きは XID_Continue。ASCII の外も Unicode 16.0 の `XID_Start`・`XID_Continue` の範囲表で判定する。`_` 1 文字は `Symbol::Underscore`。`__` で始まる識別子は誤り | 試験 `identifiers` |
| 数値 | 整数は 10 進（`0` か先頭が 0 でない並び）と 16 進（`0x`・`0X`）で、接尾辞 `i`・`u`。浮動小数点は 10 進（小数点か指数が要る。接尾辞 `f`・`h` があれば `12f`・`01f`・`00h` のように空でない数字列だけでもよい）と 16 進（小数点か `p` 指数が要る）で、接尾辞 `f`・`h`。16 進は指数の後だけ接尾辞を取る。種類は `NumberKind`（`AbstractInt`・`I32`・`U32`・`AbstractFloat`・`F32`・`F16`）で、値は評価しない | 試験 `numbers` |
| 数値の誤り | 英数字・`_`・`.` の塊（指数の文字の直後の `+`・`-` を含む）が形に合わないときの誤り。範囲は塊の全体。例: `01`・`0x`・`1e`・`1e+`・`0x1p`・`1.0u`・`0x1h`・`1_0`・`2x`・`1.2.3` | 試験 `numbers` |
| 記号 | 最長一致。2 文字・3 文字の記号（`&&`・`->`・`==`・`!=`・`>=`・`>>`・`<=`・`<<`・`--`・`++`・`||`・複合代入・`>>=`・`<<=`）と 1 文字の記号（`@` を含む）。種類は `Symbol` | 試験 `symbols_longest_match` |
| テンプレート引数の `<`・`>` | 識別子（コメントを挟んでよい）の直後の `<` を候補とし、括弧の深さが同じ `>` に出会ったとき、その組を `Symbol::TemplateArgsStart`・`Symbol::TemplateArgsEnd`（どちらも長さ 1）にする。`=`・`;`・`{`・`:` で候補を捨て、`)`・`]`・`&&`・`||` では内側の候補を捨てる（`a[b<c]>d` の `>` は組にならない）。組にならない `<`・`>` は `LessThan` などの最長一致で、組の位置で延ばすのを止める。`array<vec4<f32>>` の終わりの `>>` は 2 つの `TemplateArgsEnd` になる | 試験 `template_lists` |
| 誤り | `SyntaxError`（`message()`・`span()`・`to_diagnostic(source)`）。最初の 1 件で止める。文言は入力の断片を含まない固定の英語で 128 バイト以下。`to_diagnostic` は重大度 `Error` で、位置は `Span::location` で作る（作れないときは位置なし） | 試験 `diagnostic_positions`・`pseudo_random_inputs_hold_invariants` |
| 誤りの文言と範囲 | `unterminated block comment`（外側の `/*` の先頭・長さ 2）・`invalid numeric literal`（塊の全体）・`identifier must not start with two underscores`（識別子の全体）・`unexpected character`（その 1 文字）・`source too large`（ソースが `u32::MAX` バイトを超えるとき。先頭の長さ 0） | 試験 `block_comments`・`numbers`・`identifiers`・`source_len_bounds` |
| パニックの無さ | 走査は `char_indices` 相当の取り出しと `str::get`・`checked_*`・`try_from` で行い、添字・範囲のスライス・`unwrap` を解析の経路に置かない。固定の種で作った入力 4000 件で、`Ok` の字句が隙間なく並ぶことと `Err` の範囲・文言を確かめる | 試験 `pseudo_random_inputs_hold_invariants` |
| 対応する試験 | `lexer.rs` の `#[cfg(test)]` と、`error.rs`・`lexer.rs` の doctest | `cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::` と `cargo test -p fandhe-silicon-core --features wgsl --doc wgsl` |

## 宣言・属性・指示（4/12）

`wgsl::parser::parse(source: &str) -> Result<TranslationUnit, SyntaxError>` は純粋関数で、字句解析の結果から空白とコメントを外した列を読む。最初の誤りで `Err` を返す。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 所在 | `crates/core/src/wgsl/ast.rs`（構文木の型）と `parser.rs`（`parse`・`MAX_NESTING_DEPTH`） | `grep -n "pub " crates/core/src/wgsl/ast.rs crates/core/src/wgsl/parser.rs` |
| 指示 | 先頭に並ぶ `enable`・`requires`（識別子を `,` で区切り、末尾の `,` は可）と `diagnostic(重大度, 規則[.名前][,]);`。`Directive::Enable`・`Requires`・`Diagnostic`。宣言の後に指示の語が来ると誤り | 試験 `enable_and_requires`・`diagnostic_directive`・`directive_after_declaration_and_misplaced_attributes` |
| 宣言 | `var`（`var<...>` のテンプレート引数つき）・`override`・`const`・`alias`・`struct`・`fn`・`const_assert`。宣言の間の空の `;` は読み飛ばし、木に持たない。`struct` と `fn` の後に `;` は要らない | 試験 `variables_and_overrides`・`const_alias_struct_assert`・`attribute_kinds_on_functions` |
| 属性 | `@` に続く名前と、任意の括弧つきの引数の並び。名前の意味と引数の数は検査しない（`@diagnostic(off, a.b)` も同じ形）。括弧なしは `arguments` が `None`、`()` は空の列。`var`・`override`・`fn`・仮引数・`struct` のメンバー・戻り値の型・関数の本体の前に置ける。`const`・`alias`・`struct`・`const_assert` の前に置くと誤り | 試験 `attribute_without_and_with_empty_arguments`・`attribute_arguments_hold_expressions` |
| 範囲を持つノード | 関数の本体（`Block`）は `{` から `}` までの範囲と、中の文の列を持つ。式は「型と式（5/12）」、文は「文・診断・入口（6/12）」の節で木にする。綴りは各型の `text(source)` | 試験 `body_range_follows_braces_and_attributes`・`mismatched_brackets_are_errors` |
| 名前 | 宣言・仮引数・メンバーの名前は識別子の字句であれば受け付け、キーワード・予約語とは照らさない | 試験 `const_alias_struct_assert` |
| 入れ子の深さ | `MAX_NESTING_DEPTH` は 128。括弧・テンプレート引数・ブロックの開きを 1 つの深さで数え、超えた開きの字句で `nesting too deep`。関数の本体の `{` も 1 と数え、上限ちょうどの深さは受理する。式の深さは次の節、文の入れ子は「文・診断・入口（6/12）」の節 | 試験 `nesting_limit_in_expressions`・`nesting_limit_in_blocks` |
| 誤りの文言と範囲 | 範囲は誤りの見つかった字句。ソースの終わりでは長さ 0。文言は `expected ';'`・`expected identifier`・`expected ':'`・`expected ','`・`expected '='`・`expected '('`・`expected ')'`・`expected ']'`・`expected '{'`・`expected '}'`・`expected expression`・`expected type`・`expected declaration`・`unexpected token`・`unexpected end of source`・`nesting too deep`・`attributes are not allowed here`・`directive after declaration`。字句の誤りはそのまま返る | 試験 `error_positions_and_messages`・`lexical_errors_pass_through` |
| 文言の固定 | 文言は固定の句で 128 バイト以下。入力の識別子・数値の綴りを載せない | 試験 `messages_never_echo_input`・`pseudo_random_inputs_hold_invariants` |
| 対応する試験 | `parser.rs` の `#[cfg(test)]` と `parse` の doctest | `cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::` と `cargo test -p fandhe-silicon-core --features wgsl --doc wgsl` |

## 型と式（5/12）

式と型のテンプレート引数、属性の引数、`var`・`override`・`const` の初期値、`const_assert` の式は木になる。`parse` の入口は同じ。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 所在 | `ast.rs` の `Expression { kind, span }` と `ExpressionKind`（`Literal`・`Identifier`・`Call`・`Paren`・`Unary`・`Postfix`・`Binary`）。`parser.rs` の `expression` 以下 | `grep -n "pub " crates/core/src/wgsl/ast.rs` |
| 鎖の形 | 括弧のない鎖は 1 つのノードの `Vec` に並べる。`BinaryExpression { first, rest }`（意味は左結合）・`UnaryExpression { operators, operand }`・`PostfixExpression { base, accessors }`・`CallExpression` の引数。木の深さは括弧・呼び出し・添字・テンプレート引数の入れ子だけで増える | 試験 `precedence_and_associativity`・`unary_and_postfix_sequences`・`long_chains_do_not_overflow_the_stack` |
| 優先順位 | 前置（`-`・`!`・`~`・`*`・`&`）と後置（`[式]`・`.名前`）が最も強く、続いて `*`・`/`・`%`、`+`・`-`、比較、`&&`・`\|\|` の順。`<<`・`>>` は両辺が前置・後置までの式で、`+` などと混ぜるには括弧が要る（`a + b << c`・`a << b * c` は拒否）。演算子のない段ではノードを包まない | 試験 `precedence_and_associativity` |
| 組み合わせの制限 | `&`・`\|`・`^` は同じ演算子の鎖だけで、他の演算とは括弧なしで混ぜられない。`&&` と `\|\|` も混ぜられない。比較と shift は 1 回まで。制限に反した所では式がそこで終わり、呼び出し元の期待（`expected ';'` など）の誤りがその字句で出る | 試験 `combination_restrictions` |
| 呼び出しとリテラル | 呼ぶ先は識別子（テンプレート引数つき可）だけ。引数の末尾の `,` は可。`true`・`false` は `Literal::Bool`、数値は `Literal::Number(NumberKind)`（値は評価しない） | 試験 `calls`・`literals` |
| テンプレート引数 | 字句解析が決めた `TemplateArgsStart` が来たらテンプレート引数の並びとして読み、`LessThan` は比較として読む。戻り読みはしない | 試験 `template_arguments_versus_comparison`・`types_hold_expression_trees` |
| 入れ子の深さ | `(`・`[`・テンプレート引数・呼び出しの `(` に入る前に深さを `MAX_NESTING_DEPTH` と照らし、超える開きの字句で `nesting too deep`。属性の引数の `(` は数えない。上限ちょうどは受理する | 試験 `nesting_limit_per_construct`・`nesting_limit_in_expressions` |
| 誤り | 最初の 1 件で止まる。文言は既存の句に `expected ']'` を足したものだけで、入力の断片を含まない | 試験 `expression_error_positions`・`expression_messages_never_echo_input`・`pseudo_random_expressions_hold_invariants` |
| 対応する試験 | `parser.rs` の `#[cfg(test)]` と `ExpressionKind` の doctest | `cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::` と `cargo test -p fandhe-silicon-core --features wgsl --doc wgsl` |

## 文・診断・入口（6/12）

関数の本体と複文は、中の文を `Statement { kind, span }` の列として持つ。構文の誤りは入口の関数で位置つきの診断にし、`ContractError::ArtifactRejected` に写せる。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 所在 | `ast.rs` の `Statement`・`StatementKind` ほか、`parser.rs` の `statement` 以下、`entry.rs` の入口と写し | `grep -n "pub " crates/core/src/wgsl/ast.rs crates/core/src/wgsl/entry.rs` |
| 文の種類 | `StatementKind` は複文・`return`（式は任意）・`if`・`switch`・`loop`・`for`・`while`・呼び出し・`let`・`var`・`const`・`const_assert`・代入・`++`・`--`・`break`・`continue`・`discard`。空の `;` は木に持たない | 試験 `statement_kinds` |
| 属性 | `if`・`switch`・`loop`・`for`・`while`・複文の前に置ける。ほかの文の前では `attributes are not allowed here`。`if`・`else if`・`else`・`while`・`for`・`loop`・`switch` の本体と各節・`continuing` の本体は、`{` の前にも置ける（本体の複文が持つ） | 試験 `if_chain`・`switch_clauses`・`statement_error_positions`・`control_bodies_accept_attributes` |
| 代入 | `=` と複合代入 10 種（`+=`・`-=`・`*=`・`/=`・`%=`・`&=`・`\|=`・`^=`・`<<=`・`>>=`）。`_ = 式` は `target` が `None`。左辺は前置の `*`・`&`、識別子か括弧つきの左辺、後置の `[式]`・`.名前` | 試験 `assignments` |
| `if` | `else if` は鎖の長さに依らず `Vec` に並べ、最後の `else` は別に持つ。条件の括弧は任意 | 試験 `if_chain`・`long_statement_lists_do_not_overflow_the_stack` |
| `switch` | 節は `case` の選択子（`,` 区切り・末尾の `,` 可・`default` も可）か `default`。`:` は省ける。節が 0 個なら `expected 'case' or 'default'` | 試験 `switch_clauses`・`statement_error_positions` |
| `loop` | `continuing` は本体の最後にだけ置け、その中の最後にだけ `break if 式;` を置ける。本体の `statements` は `continuing` を含まない | 試験 `loop_continuing_break_if`・`statement_error_positions` |
| `for` | 頭の初期化・条件・更新は省ける。初期化は `let`・`var`・`const`・代入・増減・呼び出し、更新は代入・増減・呼び出し。頭の `(` は深さに数えない | 試験 `for_and_while`・`statement_error_positions` |
| 入れ子の深さ | 複文・`switch` の本体・本体の `{` と式の括弧などを同じ深さで数え、上限は 128。文の並び・`else if` の鎖・`switch` の節は `Vec` で持ち、深さに足さない。debug の既定のテストスレッドで上限ちょうどの入力が通る | 試験 `statement_nesting_limit`・`long_statement_lists_do_not_overflow_the_stack` |
| 足した誤りの文言 | `expected statement`・`expected assignment operator`・`expected 'case' or 'default'`。場違いの `else`・`case`・`default`・`continuing` は `unexpected token`。文言は固定の句で 128 バイト以下 | 試験 `statement_error_positions`・`nothing_echoes_input` |
| 入口 | `wgsl::parse_source(&str) -> Result<TranslationUnit, SyntaxFailure>`。最初の誤りで止まり、`SyntaxFailure::diagnostics()` は重大度 `Error` で位置つきの 1 件。`error()`・`into_diagnostics()`・`to_contract_error()` を持つ。純粋関数で、ファイル・環境変数・時刻・背後実装に触れず、`create_pipeline` には接続しない | 試験 `failure_has_one_located_error_diagnostic`・`parse_source` の doctest |
| 写し | `wgsl::artifact_rejected(&CompileDiagnostic) -> ContractError` は `ArtifactRejected { kind: "wgsl", reason }`（定数 `REJECTION_KIND`）を返す。`reason` は位置があれば `<行>:<列>: <文言>`、無ければ文言だけ。失敗の種類は `FailureClass::Initialization` | 試験 `mapping_shape`・`mapping_without_location` |
| 対応する試験 | `parser.rs`・`entry.rs` の `#[cfg(test)]`（固定の種の入力を `parse_source` に通す `pseudo_random_statements` を含む）と doctest | `cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::` と `cargo test -p fandhe-silicon-core --features wgsl --doc wgsl` |

## 字句解析の入力ごとの試験（7/12）

`crates/core/tests/wgsl_lexer.rs` は字句解析 `wgsl::lexer::tokenize` を外の crate から公開のパスだけで確かめる統合テストで、`crates/core/Cargo.toml` の `[[test]]`（`required-features = ["wgsl"]`）で宣言する。機材は要らない。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 空白 | 11 文字（U+0020・U+0009〜U+000D・U+0085・U+200E・U+200F・U+2028・U+2029）は単独で `Blankspace`、並びは 1 つにまとまる。U+00A0・U+3000・U+2003・U+FEFF・U+200B は `unexpected character` で、範囲はその 1 文字 | 試験 `blankspace_characters` |
| 行コメント | 7 種の改行の手前で閉じ、改行は含めない。ファイルの終わりでも閉じる。中の `/*` はブロックコメントを開かない | 試験 `line_comments` |
| ブロックコメント | 入れ子を数えて外側の閉じまでが 1 つの字句。5 万段の入れ子でも 1 つの `BlockComment` になる。閉じないものは先頭の `/*` の 2 バイトを `unterminated block comment` で指す | 試験 `block_comments_nest`・`unterminated_block_comment` |
| 識別子 | ASCII・全角・結合文字を含む綴りは 1 つの `Identifier`、キーワードの綴りも同じ。`_` 単独は `Underscore`。`__` で始まるものは識別子の全体を指して拒否する。識別子でない文字は `unexpected character` | 試験 `identifiers`・`double_underscore_prefix` |
| 整数 | 10 進・16 進と接尾辞 `i`・`u` の種類。値は評価しない | 試験 `integer_literals` |
| 浮動小数点 | 10 進・16 進の指数・小数点・接尾辞 `f`・`h` の種類。16 進の末尾の `f` は桁として読む | 試験 `float_literals` |
| 不正な数値 | 先頭の 0・接尾辞の食い違い・桁や指数の欠け・下線・余分な小数点などは、塊の全体を `invalid numeric literal` で指す | 試験 `invalid_numeric_literals` |
| 数値と記号 | `1-2`・`1e-2`・`arr[0]`・`v.xyzw` などの切り方。16 進の `+` は指数 `p` の後でだけ数に含める | 試験 `numbers_next_to_symbols` |
| 記号 | 単体の 46 個が単独で 1 つの `Symbol` になり、隣り合う記号は最長一致で切る | 試験 `symbols_longest_match`・`unexpected_characters` |
| テンプレート引数の印 | `ptr<function, i32>`・`f<T>(x)`・`a < b > (c)` などで開始・終了の印が付き、`>>` は長さ 1 の終了 2 つになる。比較・シフトの `<`・`>` は印にならない | 試験 `template_argument_marks` |
| 隙間の無さ | 空白・コメントを含む字句の範囲が先頭から終わりまで隙間なく並び、綴りをつなぐとソースに戻る | 試験 `tokens_tile_source` |
| 位置 | 行・列は 1 始まり、列と offset は UTF-8 のバイト。複数行・全角・絵文字・`\r\n` を含むソースで確かめる。`\r` だけでは行を分けない | 試験 `positions_multiline_wide_and_emoji` |
| 入口との一致 | 字句の誤りは `parse_source` を通っても同じ位置・文言で、`to_contract_error()` は `ArtifactRejected { kind: "wgsl", reason }` になる | 試験 `lexical_errors_through_parse_source` |

## 宣言・属性・指示の受理の試験（8/12）

`crates/core/tests/wgsl_decls.rs` は指示・宣言・属性を受理する入力を、公開のパスだけから外の crate として確かめる統合テストで、`crates/core/Cargo.toml` の `[[test]]`（`required-features = ["wgsl"]`）で宣言する。各入力は `parse_source` と `parser::parse` が同じ木を返すことも確かめる。機材は要らない。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| `enable` | 拡張名の並びを書いた順に持ち、末尾の `,` を許す。指示の範囲はキーワードから `;` まで | 試験 `enable_directive` |
| `requires` | 名前の並びを持つ。1 個・複数の両方を受理する | 試験 `requires_directive` |
| 指示と宣言の並び | `enable`・`requires`・`diagnostic` が書いた順に並び、後に宣言が続く。空の `;` は木に出ない。`diagnostic` は重大度・規則・任意のメンバー名を持つ | 試験 `directives_then_declarations`・`empty_semicolons_are_dropped` |
| シェーダー段の属性 | `compute`・`vertex`・`fragment`・`task` は引数なし、`mesh`・`workgroup_size` は引数つきで関数に付く。属性の範囲は `@` から終わりまで、関数の範囲は先頭の属性から始まる | 試験 `shader_stage_attributes` |
| 入出力の属性 | `builtin`・`location`・`interpolate` が仮引数と戻り値の属性に載る | 試験 `io_attributes_on_parameters_and_returns` |
| 構造体メンバーの属性 | `builtin`・`location`・`interpolate`・`blend_src` がメンバーに付き、末尾の `,` はあってもなくてもよい | 試験 `attributes_on_struct_members` |
| 属性 10 種 | `compute`・`vertex`・`fragment`・`task`・`mesh`・`workgroup_size`・`builtin`・`location`・`interpolate`・`blend_src` を、付けられる場所ごとに受理する | 試験 `ten_attribute_kinds` |
| 属性の引数 | 引数は式で、二項演算・括弧・呼び出し・末尾の `,` を含められる。`var`・`override` の属性にも付く | 試験 `attribute_arguments_hold_expressions` |
| `struct`・`alias` | メンバーの名前と型の綴り、型のテンプレート引数の有無が木に残る | 試験 `struct_declarations`・`alias_declarations` |
| `const`・`override` | `const` は型の有無にかかわらず初期値を持つ。`override` は属性・型・初期値を省ける | 試験 `const_declarations`・`override_declarations` |
| `var` | テンプレート引数（アドレス空間・アクセス）・属性・型・初期値を持ち、テンプレート引数なしの形も受理する | 試験 `var_declarations` |
| `fn` | 仮引数・戻り値・本体を持ち、仮引数の末尾の `,` を許す。本体の綴りは `{` から `}` まで | 試験 `function_declarations` |
| `const_assert` | 括弧の有無にかかわらず式を 1 つ持つ | 試験 `const_assert_declarations` |
| 全種の宣言 | コメント・空の `;` を挟んだ 7 種の宣言が書いた順に並び、各宣言の範囲の綴りが宣言の全体になる | 試験 `module_with_all_declarations` |

## 型・式・文の受理の試験（9/12）

`crates/core/tests/wgsl_exprs_stmts.rs` は型・式・文を受理する入力を、公開のパスだけから外の crate として確かめる統合テストで、`crates/core/Cargo.toml` の `[[test]]`（`required-features = ["wgsl"]`）で宣言する。各入力は `parse_source` と `parser::parse` が同じ木を返すことも確かめる。機材は要らない。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 入れ子の型 | `array<vec4<f32>, 4>` のテンプレート引数が木になり、型全体の綴りが範囲に一致する。`>>` で閉じる入れ子も 2 つの閉じとして読む | 試験 `types_with_nested_template_arguments`・`nested_template_closed_by_double_angle` |
| ポインタ・アトミック型 | `ptr<function, i32>`・`atomic<u32>` の引数を仮引数・`var`・構造体メンバーで読む | 試験 `pointer_and_atomic_types` |
| 構築式の型 | `let` の型と構築式の呼ぶ先のテンプレート引数が同じ形になる | 試験 `types_in_let_var_and_constructor` |
| 優先順位と結合 | 二項演算子の段ごとの優先順位と左結合を木の形で確かめる | 試験 `precedence_and_associativity` |
| 前置・後置 | 前置の演算子の並びと添字・メンバーの並びがソースの順に残り、各範囲が綴りに一致する | 試験 `unary_and_postfix_chains` |
| 呼び出しとリテラル | 引数の入れ子・末尾の `,`・テンプレート引数つきの呼ぶ先を読み、真偽値と数値の種類（接尾辞・16 進）を区別する | 試験 `calls_and_literals` |
| テンプレートと比較 | `f<T>(x)`・`a < b > (c)` はテンプレート引数つきの呼び出し、`a < b \|\| c > d` などは比較として読む | 試験 `template_arguments_versus_comparison` |
| 式の範囲 | 二項・呼び出し・添字・単項・括弧の式の範囲の綴りが式全体になる | 試験 `expression_spans` |
| `for`・`while` | `for` の 3 欄は文・式・文として読まれ、省略できる。`while` の条件は括弧の有無に依らない | 試験 `for_statements`・`while_statements` |
| `switch` | 節の選択子（式・`default`）・`:` の有無・末尾の `,` を読む | 試験 `switch_statements` |
| `loop` | `continuing` と `break if` を本体から分けて持つ | 試験 `loop_continuing_break_if` |
| 代入 | `=` と複合代入 10 種の演算子と範囲、左辺の形、`_ = e` を読む | 試験 `assignments_and_compound_assignments` |
| そのほかの文 | 増減・`let`・`var`・`const`・`const_assert`・`return`・`discard`・`break`・`continue`・呼び出し文・複文・`if` の鎖を種類ごとに読む。文の範囲の綴りが文全体になる | 試験 `increments_and_other_statements`・`statement_spans` |
| compute のモジュール | 制御構文と複合代入を混ぜたエントリ関数の文の並びが書いた順に残る | 試験 `compute_shader_module` |

## 構文の誤りの試験（10/12）

`crates/core/tests/wgsl_syntax_errors.rs` は構文の誤りの入力を、公開のパスだけから外の crate として確かめる統合テストで、`crates/core/Cargo.toml` の `[[test]]`（`required-features = ["wgsl"]`）で宣言する。各入力は共通の照らしで、`Err`・診断 1 件・重大度 `Error`・位置つき・行列と offset の突き合わせ・範囲がソースの内・`ArtifactRejected` への写しと 2 つの表示を確かめる。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 字句の誤り | 不明な文字・閉じないブロックコメント（先頭の `/*` を指す）・不正な数値・`__` 始まりの識別子の文言と範囲 | 試験 `lexical_errors` |
| 指示・宣言の誤り | 指示の順・宣言の欠け・型や識別子や記号の期待・ソースの終わりの文言と範囲 | 試験 `directive_and_declaration_errors` |
| 式・文の誤り | 式と文の入力ごとの文言と範囲 | 試験 `expression_errors`・`statement_errors` |
| 文言の網羅 | 入口から届く 25 種の文言が表と入れ子の試験で全部使われる | 試験 `table_covers_every_reachable_message` |
| 位置 | `\r\n`・全角・絵文字の後でも列と offset はバイトで数え、行は `\n` だけで分ける | 試験 `positions_after_multibyte_and_line_breaks` |
| ソースの終わり | 末尾の空白・改行・コメントの有無に依らず、offset はソースの長さ、長さは 0 | 試験 `errors_at_end_of_source` |
| 断片を載せない | 診断・理由・両方の表示・Debug に入力の識別子や数字の列が出ない | 試験 `messages_never_echo_input` |
| 入れ子の上限 | 括弧・呼び出し・添字・`{` は上限を超えた開きを 1 文字で指し、10 万段でも診断で返る。閉じのある入れ子は上限ちょうどを受理し 1 つ上を拒む | 試験 `nesting_limit_points_at_the_opening_token`・`nesting_limit_boundary_with_closers` |
| 固定の種の入力 | 固定の種で作った断片の並びでパニックせず、拒否は共通の照らしを通り断片が出ない | 試験 `seeded_fragments_never_panic` |

## 契約の crate の feature 越しの試験（11/12）

`crates/contract/tests/wgsl_front.rs` は、契約の crate の feature `wgsl` を有効にしたビルドから core の入口 `parse_source` と写し（`artifact_rejected`・`SyntaxFailure::to_contract_error`）を呼ぶ統合テストで、`crates/contract/Cargo.toml` の `[[test]]`（`required-features = ["wgsl"]`）で宣言する。判定には背後実装の feature の分岐を使わず（組の名前は表示のためにだけ読み）、device・背後実装・`create_pipeline` を呼ばない。値はすべてリテラルで、背後実装の feature の組を変えた実行が同じリテラルで通ることが結果の一致の証になる。

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 誤りの表 | 7 入力の文言・行・列・offset・長さと `reason` の全文（`<行>:<列>: <文言>`）。2 つの写しの経路が等しく、失敗の種類は初期化失敗 | 試験 `error_table_is_identical_across_feature_sets` |
| 組ごとの記録 | 表の `reason` と位置を連ねたバイト列の SHA-256 を、有効な背後実装の名前とともに 1 行で出し、リテラルと照らす | 同上（`-- --nocapture`） |
| 入力の型 | `PipelineInput::Wgsl` の `source` を通した結果が、直接渡した結果と同じ（受理・拒否の各 1 件） | 試験 `pipeline_input_source_matches_direct_call` |
| 受理 | 指示・宣言・文を含む入力は `Ok` | 試験 `accepts_directives_and_declarations` |
| 断片を載せない | 診断・`reason`・両方の表示・Debug に入力の語が出ず、文言は 128 バイト以下 | 試験 `messages_never_echo_input` |

## 完了の条件の確かめ（12/12）

確かめの基準は `dbcc6207`（11/12 のマージ commit）。値はすべて、基準の worktree で下のコマンドを流して見た出力である。段ごとの commit は PR 番号（件名の末尾の `(#<番号>)`）で取った。

| # | 確かめる項目 | 方法 | 結果 |
| - | ------------ | ---- | ---- |
| 1 | feature `wgsl` が既定で無効で、`lib.rs` では feature の裏に置かれる | `grep -n -e "pub mod" -e "cfg(feature" crates/core/src/lib.rs`・`grep -n wgsl crates/core/Cargo.toml crates/contract/Cargo.toml`・`grep -n -e '^default' -e '^backend-' crates/contract/Cargo.toml` | `lib.rs` は `#[cfg(feature = "wgsl")]` の次の行が `pub mod wgsl;`。core は `wgsl = []`、契約の crate は `wgsl = ["fandhe-silicon-core/wgsl"]`。契約の crate の `default` と `backend-*` の行に `wgsl` は無い。core に `default` の行は無い |
| 2 | 構文の誤りの入力で `Err` と位置つきの診断（重大度 `Error`・1 件）が返る | `cargo test -p fandhe-silicon-core --features wgsl --test wgsl_syntax_errors` | 11 passed・exit 0 |
| 3 | 解析の本体の単体試験と doctest | `cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::`・`--doc wgsl` | lib 71 passed・exit 0。doctest は 11 passed と 5 passed の 2 行・exit 0 |
| 4 | 受理する入力 | `--test wgsl_lexer`・`--test wgsl_decls`・`--test wgsl_exprs_stmts`（同じ `--features wgsl`） | 16 passed・17 passed・17 passed・どれも exit 0 |
| 5 | 契約の crate の feature 越しの写しが背後実装の feature に依らず同じ | `cargo test -p fandhe-silicon-contract --features <組> --test wgsl_front -- --nocapture`（組は `wgsl`・`wgsl,backend-vulkan`・`wgsl,backend-cuda`） | 3 組とも 4 passed・exit 0。出力の `digest=` は 3 組とも `1e8eb3e9d9e1398e820cda2c172766755475500499235d422ebea25728889b6b` |
| 6 | feature を付けない構成の依存の木が変わらない | `cargo tree -p fandhe-silicon-core -e normal --depth 1` | 根の 1 行だけで、子が無い |
| 7 | feature を付けない構成の試験が通る | `cargo test -p fandhe-silicon-core` | exit 0。lib は 230 passed（`wgsl::` の 71 を含まない）。`wgsl` の 4 つの試験ファイルは `required-features` で実行されない |
| 8 | 11 個の commit が feature を付けない構成の面を変えない | commit ごとに `git show --stat --format= <sha> -- crates/core/src/lib.rs crates/core/Cargo.toml crates/contract/Cargo.toml` と `git show --stat --format= <sha> -- crates/contract/src crates/contract/tests` | `lib.rs` の差は 2/12 の 5 行だけ（`#[cfg(feature = "wgsl")] pub mod wgsl;` を足す）。`Cargo.toml` の差は、2/12 の core と契約の crate の `[features]` の各 1 行、7/12〜10/12 の core の `[[test]]` 各 4 行、11/12 の契約の crate の `[[test]]` 4 行。`crates/contract/src` の差は 0 件。`crates/contract/tests` の差は 11/12 の `wgsl_front.rs` の追加 1 件だけ |
| 9 | 依存と CI の増減が 0 | commit ごとに `git show --stat --format= <sha> -- Cargo.lock deps-approved.toml .github scripts` | 11 個とも出力が空 |
| 10 | unsafe の増減が 0 | commit ごとに `git show -U0 --format= <sha> -- crates scripts` の追加・削除行のうち `unsafe` を含む行を数える。`grep -n forbid crates/core/src/lib.rs`・`grep -rn unsafe crates/core/src/wgsl/` | 11 個とも 0 行。`lib.rs` の 48 行目は `#![forbid(unsafe_code)]`。`crates/core/src/wgsl/` に `unsafe` を含む行は 0 行 |
| 11 | CI | `gh run view 49027001615 --json status,conclusion,headSha,jobs` | `ci.yml` の main への push の run。headSha は `dbcc6207d1e568377cdd349943ff130c1ed770a7`、status は completed、conclusion は success。`make verify + build-profiles (macos-latest)` と `ci-complete` を含む 8 つの job が success、`PR title` の job は skipped |

## 段の表

| 段 | Issue | 内容 |
| -- | ----- | ---- |
| 1/12 | #16054 | 頁の骨組みと現状 |
| 2/12 | #16055 | feature `wgsl` と解析の module の骨組み・ソース上の位置の型 |
| 3/12 | #16056 | 字句解析 |
| 4/12 | #16057 | 宣言・属性・指示の構文の解析 |
| 5/12 | #16058 | 型と式の構文の解析 |
| 6/12 | #16059 | 文の構文の解析と、構文の誤りの診断・入口の関数 |
| 7/12 | #16060 | 字句解析の入力ごとの試験 |
| 8/12 | #16061 | 宣言・属性・指示の受理の試験 |
| 9/12 | #16062 | 型・式・文の受理の試験 |
| 10/12 | #16063 | 構文の誤りの入力ごとの診断と `Err` の試験 |
| 11/12 | #16064 | 契約の crate の feature 越しの試験 |
| 12/12 | #16065 | 完了の条件の確かめ（本節） |

親 Issue は #1655。

## 確かめ方

```sh
grep -n -e "pub mod" -e "cfg(feature" crates/core/src/lib.rs
grep -n forbid crates/core/src/lib.rs
cargo tree -p fandhe-silicon-core -e normal --depth 1
grep -rn -i wgsl crates/core/src crates/core/Cargo.toml
grep -n -A5 "Wgsl {" crates/core/src/execution.rs
git grep -n Wgsl -- crates/contract crates/upper crates/exec
grep -n "fandhe-silicon-core/" crates/contract/Cargo.toml
grep -n wgsl crates/core/Cargo.toml crates/contract/Cargo.toml
grep -n "pub " crates/core/src/wgsl/lexer.rs crates/core/src/wgsl/error.rs
grep -n "pub " crates/core/src/wgsl/ast.rs crates/core/src/wgsl/parser.rs crates/core/src/wgsl/entry.rs
cargo test -p fandhe-silicon-core --features wgsl --lib wgsl::
cargo test -p fandhe-silicon-core --features wgsl --doc wgsl
cargo test -p fandhe-silicon-core --features wgsl --test wgsl_lexer
cargo test -p fandhe-silicon-core --features wgsl --test wgsl_decls
cargo test -p fandhe-silicon-core --features wgsl --test wgsl_exprs_stmts
cargo test -p fandhe-silicon-core --features wgsl --test wgsl_syntax_errors
cargo test -p fandhe-silicon-contract --features wgsl --test wgsl_front
cargo test -p fandhe-silicon-contract --features wgsl,backend-vulkan --test wgsl_front
cargo test -p fandhe-silicon-contract --features wgsl,backend-cuda --test wgsl_front
cargo test -p fandhe-silicon-core
grep -n -e '^default' -e '^backend-' crates/contract/Cargo.toml
git show --stat --format= <sha> -- crates/core/src/lib.rs crates/core/Cargo.toml crates/contract/Cargo.toml
git show --stat --format= <sha> -- crates/contract/src crates/contract/tests
git show --stat --format= <sha> -- Cargo.lock deps-approved.toml .github scripts
grep -rn unsafe crates/core/src/wgsl/
gh run view 49027001615 --json status,conclusion,headSha,jobs
```
