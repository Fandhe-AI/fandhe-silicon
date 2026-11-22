# Metal の背後実装の GPU family の問いの答えと能力の表の値（TASK-185）の所在と本リポの現状

TASK-185 の作業のうち、Metal の背後実装が Apple の GPU family を問う順と、`supportsFamily` の答えを `NO` に差し替えたときの能力の表の値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。能力の表と問合せは [metal-capability-query](metal-capability-query.md) にある。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-185。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 問う順の関数 | `highest_apple_family`（macOS 以外でもビルドされる） | `grep -n 'fn highest_apple_family' crates/contract/src/backend_metal.rs` |
| 捕捉の関数 | `imp` module の `capture_capabilities`（差し込みなし）と `capture_with_no_above`（`supportsFamily` の答えを `highest_apple_family` に渡す） | `grep -n -e 'fn capture_capabilities' -e 'fn capture_with_no_above' crates/contract/src/backend_metal.rs` |
| 差し込みの欄 | `imp` module の `Faults::apple_family_no_above`（非公開） | `grep -n 'apple_family_no_above' crates/contract/src/backend_metal.rs` |
| 試験 | `backend_metal::family_answer_tests`。device に触らない | `cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::family_answer_tests` |

## 問いの答えと能力の表の値（1/3）

`highest_apple_family` は、世代 9 から 1 へ順に答えを問い、最初に真を返した世代を返す。どの世代でも偽なら Apple の family なし（`None`）。真を返した後の世代は問わない。上限 `Some(c)` を渡すと、世代が `c` より高い問いは答えの関数を呼ばずに偽とする（`c` が 0 のときはどの世代も偽）。
`Faults::apple_family_no_above` が `Some(c)` のとき、`request_with` は device を作った後に能力の判定の材料を捕捉し直し、その上限を `highest_apple_family` に渡す。上限を渡すのはこの捕捉し直しだけで、捕捉し直しでは世代が `c` より高い family の `supportsFamily` を呼ばない。device を作るときの最初の捕捉（`capture_capabilities`）には上限を渡さない。能力の判定に使うのは捕捉し直した値。

`c` ごとの family の 7 行の値（答えの関数が、上限以下のどの世代の問いにも真を返すとき。下の 2 本目の試験の条件）:

| 鍵 | `c` = 0 | 1〜3 | 4〜5 | 6 | 7〜9 |
| -- | ------- | ---- | ---- | - | ---- |
| `FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX` | `Unlisted` | `NotSupported` | `NotSupported` | `NotSupported` | `S2` |
| `FEATURE_SHADER_F16` | `Unlisted` | `S2` | `S2` | `S2` | `S2` |
| `FEATURE_SUBGROUP` | `Unlisted` | `Unlisted` | `Unlisted` | `Unlisted` | `S2` |
| `FEATURE_SUBGROUP_BARRIER` | `Unlisted` | `Unlisted` | `S2` | `S2` | `S2` |
| `FEATURE_SHADER_FLOAT32_ATOMIC` | `Unlisted` | `Unlisted` | `Unlisted` | `Unlisted` | `S2` |
| `FEATURE_MAPPABLE_PRIMARY_BUFFERS` | `NotSupported` | `S2` | `S2` | `S2` | `S2` |
| `FEATURE_TEXTURE_COMPRESSION_ASTC_HDR` | `Unlisted` | `NotSupported` | `NotSupported` | `S2` | `S2` |

`c` が 0 の捕捉は Apple の family を持たない捕捉と同じで、各行の `without_apple` の値になる。`S2` は `S2`・理由なし・`RuntimeApi`、`NotSupported` は `Unsupported`・`NotSupported`・`RuntimeApi`、`Unlisted` は core の `UNLISTED_FEATURE_QUERY` と同じ値。どの値も `S0` でない。
`FEATURE_VULKAN_EXTERNAL_MEMORY_FD` は、どの `c` でも `Unsupported`・`NoApi`・`RuntimeApi`。

試験（device に触らない）:

| 試験 | 確かめること |
| ---- | ------------ |
| `the_first_yes_is_captured_and_no_call_is_made_above_the_ceiling` | 上限と答えの 7 組で、捕捉する世代と答えの関数を呼んだ世代の並び。上限なしで 6 以下に真なら 6 で `[9, 8, 7, 6]`、上限 6 で 4 以下に真なら 4 で `[6, 5, 4]`、上限 0 なら `None` で 1 回も呼ばない |
| `a_no_above_the_ceiling_gives_the_table_value_and_not_s0` | 上限 `c`（0〜9）を渡しどの問いにも真と答えた捕捉で、family の 7 行が上の表の値で `S0` でなく、`FEATURE_VULKAN_EXTERNAL_MEMORY_FD` が `Unsupported`・`NoApi`・`RuntimeApi` |
| `expected_names_every_family_row_once` | 試験の期待の表の鍵が、能力の表の family の行と同じ並びで 1 対 1 |

確かめ方: `cargo test -p fandhe-silicon-contract --all-features --lib backend_metal::family_answer_tests`（3 件が通る）。

## 答えを差し替えた device の試験（2/3）

`imp` module の `family_no_device_tests` に、`Faults::apple_family_no_above` を付けて `request_with` で作った device の試験を 2 本置く。`cargo test` の既定では流れない。

| 項目 | 値 |
| ---- | -- |
| module | `backend_metal::imp::family_no_device_tests`（macOS でだけビルドされる） |
| `#[ignore]` | `touches the Metal device; run only in a dedicated device session` |

| 試験 | 確かめること |
| ---- | ------------ |
| `a_no_above_the_ceiling_gives_the_table_values_over_the_device` | 上限 `c` が 0〜7 の device で、family の 7 行の `query_ex` が 1/3 の表の値、`query` がその段階。`FEATURE_VULKAN_EXTERNAL_MEMORY_FD` が `Unsupported`・`NoApi`・`RuntimeApi` |
| `an_answered_no_is_distinct_from_the_capture_failure` | 上限 0 の device の family の 7 行が 1/3 の表の `c` = 0 の値で、`query` が `Unsupported`。`Faults::capability_capture_fails` の device と、2 つの差し込みを重ねた device の 7 行は `S0`・理由なし・根拠なし |

期待の値は 1/3 の試験と同じ表（`family_answer_tests::EXPECTED`）から取る。前提: 上限 `c` ちょうどの世代まで本物の device が `supportsFamily` に真と答えるので、試験を流す機材の最高世代は 7 以上であること（7 未満では表の値と合わない）。

確かめ方: `cargo test -p fandhe-silicon-contract --features backend-metal --lib backend_metal::imp::family_no_device_tests`（macOS で 2 件が `ignored` と数えられる）。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 1/3 | GPU family の問いの答えの差し込みと能力の表の値の試験を足す | #3812 |
| 2/3 | GPU family の問いの答えを差し替えた device の要る試験を ignore 付きで足す | #3813 |
