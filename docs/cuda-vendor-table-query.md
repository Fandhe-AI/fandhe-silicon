# CUDA の背後実装の資料を根拠にする能力の値（TASK-146）の所在と本リポの現状

TASK-146 の作業のうち、CUDA の背後実装の `Capabilities::query`・`query_ex` が、実行時の問合せではなく資料の表を根拠に返す値の所在と、本リポで観測できる事実を置く。
spec の本文は転記しない（[spec-confidentiality](../.claude/rules/spec-confidentiality.md)）。

## 記録の所在

記録の正は private spec 側にある（`docs/spec/05-tasks.md` の TASK-146。ポインタのみ）。内容・理由・経緯は本書に置かない。

## 所在

| 項目 | 事実 | 確かめ方 |
| ---- | ---- | -------- |
| 規則の種類 | `crates/contract/src/backend_cuda.rs` の `CudaRule::VendorTable(VendorSource)`。どちらも非公開 | `git grep -n "VendorTable\|struct VendorSource" -- crates/contract/src/backend_cuda.rs` |
| 返す値 | 同じファイルの `VENDOR_TABLE_QUERY` | 同左 |
| 表の行 | 同じファイルの `CUDA_FEATURE_TABLE` の `FEATURE_IMMEDIATES`・`FEATURE_MEMORY_DECORATION_VOLATILE` の 2 行 | `git grep -n -e "feature: FEATURE_IMMEDIATES" -e "feature: FEATURE_MEMORY_DECORATION_VOLATILE" -- crates/contract/src/backend_cuda.rs` |
| 規則の当て方 | 同じファイルの `evaluate`（`cuda_capability_of` から呼ばれる） | 同左 |
| 資料の欄の検査 | 同じファイルの `vendor_sources_are_filled`（`const fn`）と、それを表に当てる `const` の `assert!` | 同左 |
| 能力の表のほかの行 | [cuda-capability-query](cuda-capability-query.md)・[cuda-vulkan-external-memory-query](cuda-vulkan-external-memory-query.md) | 同左 |
| 試験 | 同じファイルの `vendor_table_tests` module の 5 本と、`volatile_feature_tests` module の 3 本。device に触らない | 下の「確かめ方」 |

## 資料を根拠にする行（3/6）

`VendorTable` の行は、根拠の資料を `VendorSource` の 3 つの欄で持つ。

| 欄 | 中身 |
| -- | ---- |
| `document` | 資料の名前 |
| `version` | 資料の版 |
| `section` | その版での節の番号と見出し |

行の `source` は `<資料の名前> <版>: <節>` の 1 本の文字列で、試験が 3 つの欄と照らす。
3 つの欄と `source` のどれかが空（空白だけを含む）の行を `CUDA_FEATURE_TABLE` に足すと、`const` の `assert!` が落ちてコンパイルできない。
表は背後実装のソースの中の `static` で、`query`・`query_ex` はファイル・環境変数・下位の API を読まない。

今の行は 2 つ。

| 鍵 | 資料 | 版 | 節 | 資料が書くこと |
| -- | ---- | -- | -- | -------------- |
| `FEATURE_IMMEDIATES` | [CUDA C++ Programming Guide](https://docs.nvidia.com/cuda/archive/12.6.0/cuda-c-programming-guide/index.html) | 12.6 | 14.5.10.3 Function Parameters | カーネルの仮引数は定数メモリで device に渡る。大きさの上限は Volta 以降と、それより前の世代で違う |
| `FEATURE_MEMORY_DECORATION_VOLATILE` | [PTX ISA](https://docs.nvidia.com/cuda/parallel-thread-execution/index.html) | 9.5 | 8 Memory Consistency Model | volatile の操作は、整合性の要件を破るコンパイラの最適化を抑える |

`FEATURE_IMMEDIATES` の操作は `dispatch_ex` の定数（`ConstantBinding`）で、カーネルの引数として渡る（[cuda-dispatch-record](cuda-dispatch-record.md)）。
大きさの上限は `FEATURE_IMMEDIATES` の行が持たず、`max_immediate_size` が compute capability と driver の版から決めて `dispatch_ex` が照らす（[cuda-dispatch-extents](cuda-dispatch-extents.md)）。
`dispatch_ex` は、定数を受けるかどうかを`FEATURE_IMMEDIATES` の行の値で決めない。dispatch の投入の門（`DISPATCH_EXECUTION_ENABLED`）も能力の値を変えず、値は門によらず同じ。

`FEATURE_IMMEDIATES` の行の値を読む口は、`query`・`query_ex` のほかに、利用者が宣言した能力の要求の照らし（[cuda-capability-insufficient](cuda-capability-insufficient.md)）がある。
7.5 以上の device では、`FEATURE_IMMEDIATES` の `S1` の要求は満たされ、`S2` 以上の要求は実際の段階 `S1` の `CapabilityInsufficient` になる。

返す値:

| compute capability | level | 理由 | 根拠 |
| ------------------ | ----- | ---- | ---- |
| `MIN_COMPUTE_CAPABILITY`（7.5）以上 | `S1` | なし | `StaticVendorTable` |
| 7.5 より低い | `Unsupported` | `NotSupported` | `RuntimeApi` |

どちらも、ホストメモリのマップの可否の属性の捕捉によらない。7.5 より低い device の値は、能力の表のほかの行（`NoApi` の行を除く）と同じ値で、資料の表より先に決まる。
鍵の一覧（`FEATURE_QUERY_KEYS`）の中で、CUDA の device が `S1` か `StaticVendorTable` を返す鍵は `FEATURE_IMMEDIATES` と `FEATURE_MEMORY_DECORATION_VOLATILE` の 2 つだけ。

## device に触らない試験（5/6）

| 試験 | 入力 | 照らす値 |
| ---- | ---- | -------- |
| `immediates_are_s1_from_the_vendor_table_at_7_5_and_above` | compute capability 7.5・8.0・9.0・99.9 × 属性（不明・偽・真） | `S1`・理由なし・`StaticVendorTable` |
| `immediates_are_not_supported_below_7_5` | 1.0・5.3・7.0・7.4 × 属性 3 つ | `Unsupported`・`NotSupported`・`RuntimeApi` |
| `only_vendor_rows_return_s1_and_the_static_vendor_table` | 鍵の一覧のすべての鍵 × 1.0・7.4・7.5・9.0 × 属性 3 つ | `S1` と `StaticVendorTable` は、7.5 以上の 2 つの鍵でだけ、必ず組で返る |
| `the_source_of_a_vendor_row_joins_document_version_and_section` | 表の `VendorTable` の行 | `source` が 3 つの欄をつないだ文字列と等しく、行は 2 つ |
| `volatile_feature_tests` の 3 本 | `FEATURE_MEMORY_DECORATION_VOLATILE` の行と値 | 行が 1 つで欄が埋まる。7.5 以上は `S1`・理由なし・`StaticVendorTable`、7.5 より低ければ `Unsupported`・`NotSupported`・`RuntimeApi` |
| `a_vendor_row_without_a_document_version_or_section_is_refused` | 3 つの欄と `source` の 1 つを、空・空白・タブと改行にした行。1 行だけの表と、埋まった行の後ろに置いた表 | `vendor_sources_are_filled` が偽。空の表と埋まった行だけの表は真 |

要求の照らしは、`tests` module の `pipeline_request_accepts_s1_but_not_s2_from_the_vendor_table` が、7.5 の `S1`（通る）・7.5 の `S2`（不足）・7.4 の `S1`（不足）で照らす。
既存の `table_passes_the_common_checks`（feature `test-support`）は、新しい行を含む表を、鍵の一覧との突き合わせと共通の規則の検査に通す。
`vulkan_only_feature_tests` の `the_other_seven_rows_keep_their_keys_and_rules` は、この行の鍵・資料の名前・版・節も照らす。

### 確かめ方

```bash
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::vendor_table_tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib backend_cuda::volatile_feature_tests
cargo test -p fandhe-silicon-contract --features backend-cuda,test-support --lib backend_cuda::tests
cargo test -p fandhe-silicon-contract --features backend-cuda --lib pipeline_request_accepts_s1_but_not_s2_from_the_vendor_table
```

1 本目は `5 passed; 0 failed; 0 ignored`、2 本目は `3 passed; 0 failed; 0 ignored`、3 本目は `0 failed`、4 本目は `1 passed; 0 failed; 0 ignored` になる。

## 段

| 段 | 内容 | Issue |
| -- | ---- | ----- |
| 3/6 | 資料を根拠にする規則の種類と `FEATURE_IMMEDIATES` の行を足す | #3690 |
| 5/6 | 値・床の順・資料の欄の device に触らない試験を足す | #3692 |
