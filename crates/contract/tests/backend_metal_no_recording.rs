//! Metal の背後実装（`src/backend_metal.rs`）が持つ記録の操作の範囲を、ソースの文字列で機械的に守る
//! （TASK-775 のポインタ）。
//!
//! 持つのは compute の dispatch の記録（compute encoder の生成・バッファ・定数・共有メモリの設定・dispatch）と、
//! バッファのコピー・クリアの記録（blit encoder の生成・バッファ間のコピー・0 埋め）。
//! 描画の記録の呼び出し・イベント・完了ハンドラに当たる呼び出しと、blit encoder のほかの操作（テクスチャ・テンソル・
//! 間接コマンド・カウンタ・fence など）がコード本体に現れたら落とす。
//! 捕捉の API の語（`MTLCapture`・`CaptureManager`）も持たない（TASK-1918 のポインタ）。
//! 描画の記録先の作成（TASK-843 のポインタ）だけは、render encoder の語と `setDepthStencilState` を持つ決まった行（字句・持ち主の関数・個数を固定）と、
//! `graphics` の転送の中の 3 つの header の feature を許す。
//! 描画の記録（`record_draw`）の 4 つの呼び出し（パイプラインの設定・頂点バッファと定数の束縛・三角形の描画）は、決まった行にだけ許す。
//! 描画先からバッファへの写し（TASK-597 のポインタ）は、写しの 1 行（`encode_target_copy`）と、読む前に 0 で埋めるパスの render encoder を
//! 作る 1 行（`encode_target_fill`）にだけ許し、製品のビルドでは記録しないこと（`TARGET_COPY_ENABLED`）も照らす。
//! ただし feature `fault-injection` の試験用の門の待ちを積む 1 行（`encode_gate_wait` の中）だけは除き、
//! その行がコード本体にちょうど 1 つで、門の関数の中にあることを別の試験で照らす（TASK-319 のポインタ）。
//! 問合せの組の作成・書き込み・解決（TASK-609 のポインタ）は、決まった行と 2 つの header の feature
//! （`MTLCounters`・`MTLComputePass`）だけで許す。標本の取り先の設定の 3 つの `// SAFETY:` は別に数える。
//! `contents()` 越しの `copy_nonoverlapping` による読み書きの 2 つの `// SAFETY:` は、そのバッファを使った投入が
//! すべて完了していることの確かめに根拠を置く。compute encoder へ設定する 3 つの `unsafe` ブロックと、blit encoder へ
//! バッファ間のコピーと描画先からの写しを積む 1 つずつの `// SAFETY:` は、呼ぶメソッドごとに 1 つずつあり、CPU 側で確かめた前提の語句を保つ。
//! バッファを渡す 3 つ（束縛の設定・コピー・写し）は、CPU の読み書きと重ならない根拠の語句も保つ。関数の定数の設定の SAFETY
//! （記録に関わらない `setConstantValue_type_atIndex` の呼び出し）は別に 1 つだけ数える。
//! テクスチャの記述子を作る呼び出し（`texture2DDescriptorWithPixelFormat_width_height_mipmapped`）の SAFETY も別に 1 つだけ数える。
//! `create_texture` の記述子へ大きさなどを渡す呼び出し（`texture_plan` の値を渡す）の SAFETY も別に 1 つだけ数える。
//! 描画のパイプラインの記述子と描画パスの記述子から色の添え物を取る呼び出し（`objectAtIndexedSubscript`）の SAFETY は別に 2 つだけ数える。
//! 問合せの結果は、投入の完了の後に CPU が標本の入れ物を読んで解決先へ書く。標本の入れ物を CPU から読む呼び出しの `// SAFETY:` を別に 1 つだけ数える。
//! GPU の blit で解決する呼び出し（`resolveCounters`）は、どの行にも置かない。
//! 対象はソースの文字列なので feature・target ではゲートせず、Metal の型にも device にも触らない
//! （どの OS でも流れる）。`unsafe` の個数の試験（`backend_metal_unsafe_count.rs`）と同じ読み方をする。

const SOURCE: &str = include_str!("../src/backend_metal.rs");

/// dispatch とバッファのコピー・クリアの記録を超える操作（描画・イベント・完了ハンドラ・使わない blit の操作など）に当たる語。
/// 大文字と小文字を区別せず、部分一致で見る。blit encoder の、使う 2 つ（`fillBuffer_range_value` とバッファ間のコピー）の
/// ほかのメソッドは、どれもこの表の語を含む。
/// 追加するときは、同期の根拠を書き直す変更と同じ PR の中で表も直す。
const FORBIDDEN_WORDS: &[&str] = &[
    "renderCommandEncoder",
    "dispatchThreads",
    "addCompletedHandler",
    "RenderCommandEncoder",
    "parallelRenderCommandEncoder",
    "resourceStateCommandEncoder",
    "accelerationStructureCommandEncoder",
    "encodeSignalEvent",
    "encodeWaitForEvent",
    "useResource",
    "addScheduledHandler",
    "presentDrawable",
    "copyFromTexture",
    "toTexture",
    "generateMipmaps",
    "synchronizeResource",
    "synchronizeTexture",
    "TextureAccessCounters",
    "optimizeContentsFor",
    "copyFromTensor",
    "IndirectCommandBuffer",
    "resetCommandsInBuffer",
    "sampleCounters",
    "resolveCounters",
    "updateFence",
    "waitForFence",
    "drawPrimitives",
    "setRenderPipelineState",
    "setVertexBuffer",
    "setVertexBytes",
    "setFragment",
    "setViewport",
    "setScissorRect",
    "setIndexBuffer",
    "MTLCapture",
    "CaptureManager",
];

/// `setFragment` の語を持ってよい、描画のパイプラインの記述子の 1 行（前後の空白を除いた字句）。
const FRAGMENT_FUNCTION_LINE: &str = "descriptor.setFragmentFunction(Some(&fragment));";
const FRAGMENT_FUNCTION_FN: &str = "fn new_render_pipeline(";

/// `copyFromTexture` の語を持ってよい、描画先からバッファへの写しの行の頭（前後の空白を除いた字句）と、その持ち主。
const TARGET_COPY_LINE: &str =
    "encoder.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_";
const TARGET_COPY_FN: &str = "fn encode_target_copy(";

/// render encoder の語（`renderCommandEncoder`・`RenderCommandEncoder`）を持ってよい行。
/// （前後の空白を除いた字句、持ち主、個数）。持ち主は行を囲む最も近い関数の宣言の頭か、行そのもの（`use`・`type`・`const`）。
const RENDER_ENCODER_LINES: &[(&str, &str, usize)] = &[
    (
        "use objc2_metal::MTLRenderCommandEncoder;",
        "use objc2_metal::MTLRenderCommandEncoder;",
        1,
    ),
    (
        ".renderCommandEncoderWithDescriptor(&descriptor)",
        "fn new_render_recording(",
        1,
    ),
    // 写しの前に描画先を 0 で埋める、描画の無いパス。
    (
        ".renderCommandEncoderWithDescriptor(&pass)",
        "fn encode_target_fill(",
        1,
    ),
    (
        "const RENDER_ENCODER_CALL: &str = \"renderCommandEncoderWithDescriptor\";",
        "const RENDER_ENCODER_CALL: &str = \"renderCommandEncoderWithDescriptor\";",
        1,
    ),
    (
        "type RenderEncoderObject = Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>;",
        "type RenderEncoderObject = Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>;",
        1,
    ),
];

/// 描画の記録の 4 語と、ビューポート・シザー矩形の設定の 2 語を持ってよい行（語、前後の空白を除いた行の頭の字句、持ち主、個数）。
const DRAW_RECORD_LINES: &[(&str, &str, &str, usize)] = &[
    (
        "setRenderPipelineState",
        "objc.setRenderPipelineState(&found.state);",
        "fn record_draw(",
        1,
    ),
    (
        "setVertexBuffer",
        "unsafe { objc.setVertexBuffer_offset_atIndex(Some(&found.buffer), 0, index) };",
        "fn record_draw(",
        1,
    ),
    (
        "setVertexBytes",
        "unsafe { objc.setVertexBytes_length_atIndex(pointer, bytes.len(), *slot) };",
        "fn record_draw(",
        1,
    ),
    (
        "drawPrimitives",
        "unsafe { objc.drawPrimitives_vertexStart_vertexCount(triangle, 0, count) };",
        "fn record_draw(",
        1,
    ),
    (
        "setViewport",
        "entry.encoder.setViewport(objc2_metal::MTLViewport {",
        "fn set_viewport(",
        1,
    ),
    (
        "setScissorRect",
        "entry.encoder.setScissorRect(objc2_metal::MTLScissorRect {",
        "fn set_scissor_rect(",
        1,
    ),
];

/// `setDepthStencilState` を持ってよい 1 行（前後の空白を除いた字句、持ち主、個数）。
const DEPTH_STENCIL_LINE: (&str, &str, usize) = (
    "encoder.setDepthStencilState(Some(state));",
    "fn new_render_recording(",
    1,
);

/// `endEncoding` を持ってよい行の持ち主と個数。`drop` は `impl Drop for MetalDevice` の中のものを指す。
const END_ENCODING_OWNERS: &[(&str, usize)] = &[
    ("fn encode_transfers(", 1),
    ("fn encode_run(", 1),
    ("fn encode_target_copy(", 1),
    ("fn encode_target_fill(", 1),
    // 標本を取る compute pass を閉じる（`MetalSamplePass::close`）。
    ("fn close(", 1),
    ("fn new_render_recording(", 1),
    ("impl Drop for MetalDevice::fn drop(", 1),
    // 投入する描画の記録先の encoder を、表から取り除いた直後に閉じる。
    ("fn take_render_recording(", 1),
    // 捨てられた描画の記録先の encoder を、表から取り除いた後に閉じる。
    ("fn close_discarded_render_encoders(", 1),
    // 表に入れる前の `GpuOnly` のバッファを 0 にする blit encoder を閉じる。
    ("fn fill_zero_on_gpu(", 1),
];

/// 持ち主を求める。行を囲む最も近い `fn` の宣言の頭。`fn drop(` のときはその `impl` の行を前に付ける。
fn owner_of(code: &[(usize, &str)], index: usize) -> String {
    let fn_at = (0..=index)
        .rev()
        .find(|i| {
            let t = code[*i].1.trim_start();
            t.starts_with("fn ") || t.starts_with("pub fn ") || t.starts_with("unsafe fn ")
        })
        .expect("enclosing fn");
    let head = code[fn_at].1.trim_start();
    let head = &head[head.find("fn ").unwrap()..];
    let head = &head[..head.find('(').unwrap() + 1];
    if head == "fn drop(" {
        let impl_at = (0..fn_at)
            .rev()
            .find(|i| code[*i].1.trim_start().starts_with("impl "))
            .expect("enclosing impl");
        let impl_head = code[impl_at].1.trim().trim_end_matches('{').trim();
        return format!("{impl_head}::{head}");
    }
    head.to_string()
}

/// objc2-metal の feature に入っていてはならない、encoder 系の header 名。
const FORBIDDEN_FEATURES: &[&str] = &[
    "MTLRenderCommandEncoder",
    "MTLBlitPass",
    "MTLComputePass",
    "MTLRenderPass",
];

/// 問合せの組のために、依存の行へちょうど 1 回ずつ置く objc2-metal の header の feature。
const QUERY_OBJC2_FEATURES: &[&str] = &["MTLCounters", "MTLComputePass"];

/// `graphics` の転送の中に、この集合ちょうどで置く objc2-metal の header の feature。
const GRAPHICS_OBJC2_FEATURES: &[&str] = &[
    "MTLPixelFormat",
    "MTLRenderPipeline",
    "MTLTexture",
    "MTLRenderPass",
    "MTLRenderCommandEncoder",
    "MTLDepthStencil",
];

const MANIFEST: &str = include_str!("../Cargo.toml");

/// `FORBIDDEN_WORDS` の照らしから除く、試験用の門の待ちを積む 1 行（前後の空白を除いた字句）。
const GATE_WAIT_LINE: &str = "buffer.encodeWaitForEvent_value(event, value);";

/// `GATE_WAIT_LINE` を持ってよい関数の宣言の行と、その直前に置く cfg の行。
const GATE_WAIT_FN: &str = "fn encode_gate_wait(";
const GATE_WAIT_CFG: &str = "#[cfg(feature = \"fault-injection\")]";

/// `contents()` の 2 つの `// SAFETY:` が含んでいなければならない、根拠の語句。
const SAFETY_RATIONALE: &[&str] = &["使った投入がすべて完了していること", "表の錠"];

/// 行頭（空白を除く）が `//`・`///`・`//!` の行を外した本体の各行を返す。
fn code_lines() -> impl Iterator<Item = (usize, &'static str)> {
    SOURCE
        .lines()
        .enumerate()
        .map(|(i, line)| (i + 1, line))
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
}

const FIX_HINT: &str = "If you are adding operations beyond dispatch, buffer copy/clear recording, the creation of render recorders and the fixed draw-recording lines of `record_draw` (or other encoders) to the Metal backend, \
write the synchronization rationale of the `// SAFETY:` comments around `contents()` and of the encoder \
setters in src/backend_metal.rs (and the module-level comment) first, then update the tables in this test. \
Also revisit how `free` and `release_finished` hand buffers to the reuse pool (release only when every \
submission that used the buffer has finished).";

#[test]
fn backend_metal_code_has_no_words_beyond_compute_dispatch() {
    let mut hits = Vec::new();
    for (no, line) in code_lines() {
        let render_line = RENDER_ENCODER_LINES
            .iter()
            .any(|(text, _, _)| line.trim().starts_with(text));
        for word in FORBIDDEN_WORDS {
            if *word == "encodeWaitForEvent" && line.trim() == GATE_WAIT_LINE {
                continue;
            }
            if *word == "setFragment" && line.trim() == FRAGMENT_FUNCTION_LINE {
                continue;
            }
            if *word == "copyFromTexture" && line.trim().starts_with(TARGET_COPY_LINE) {
                continue;
            }
            if render_line && (*word == "renderCommandEncoder" || *word == "RenderCommandEncoder") {
                continue;
            }
            if DRAW_RECORD_LINES
                .iter()
                .any(|(w, text, _, _)| w == word && line.trim() == *text)
            {
                continue;
            }
            if line.to_lowercase().contains(&word.to_lowercase()) {
                hits.push(format!(
                    "src/backend_metal.rs:{no}: `{word}` in `{}`",
                    line.trim()
                ));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "backend_metal.rs must only record compute dispatches and buffer copy/clear:\n{}\n{FIX_HINT}",
        hits.join("\n")
    );
}

/// 門の待ちの行はコード本体にちょうど 1 つで、`fault-injection` の cfg の付いた `encode_gate_wait` の中にある。
#[test]
fn the_gate_wait_is_the_only_event_wait_and_sits_in_the_fault_injection_gate() {
    let code: Vec<(usize, &str)> = code_lines().collect();
    let waits: Vec<usize> = code
        .iter()
        .filter(|(_, line)| line.trim() == GATE_WAIT_LINE)
        .map(|(i, _)| *i)
        .collect();
    assert_eq!(waits.len(), 1, "gate wait lines: {waits:?}\n{FIX_HINT}");
    let fns: Vec<usize> = code
        .iter()
        .filter(|(_, line)| line.trim_start().starts_with(GATE_WAIT_FN))
        .map(|(i, _)| *i)
        .collect();
    assert_eq!(fns.len(), 1, "gate fn lines: {fns:?}\n{FIX_HINT}");
    let (start, wait) = (fns[0], waits[0]);
    let between = code
        .iter()
        .filter(|(i, line)| *i > start && *i < wait && line.contains("fn "))
        .count();
    assert!(
        start < wait && between == 0,
        "gate wait is outside {GATE_WAIT_FN}\n{FIX_HINT}"
    );
    let cfg = code
        .iter()
        .rev()
        .find(|(i, line)| *i < start && line.trim_start().starts_with("#["))
        .map(|(_, line)| line.trim());
    assert_eq!(cfg, Some(GATE_WAIT_CFG), "{FIX_HINT}");
}

#[test]
fn objc2_metal_features_do_not_include_other_encoder_headers() {
    let line = MANIFEST
        .lines()
        .find(|l| l.trim_start().starts_with("objc2-metal"))
        .expect("objc2-metal dependency line");
    let mut hits = Vec::new();
    for feature in FORBIDDEN_FEATURES {
        if QUERY_OBJC2_FEATURES.contains(feature) {
            continue;
        }
        if line.contains(&format!("\"{feature}\"")) {
            hits.push(*feature);
        }
    }
    assert!(
        hits.is_empty(),
        "objc2-metal must not enable these encoder features: {hits:?}\n{FIX_HINT}"
    );
    for feature in QUERY_OBJC2_FEATURES {
        assert_eq!(
            line.matches(&format!("\"{feature}\"")).count(),
            1,
            "`{feature}` in the dependency line\n{FIX_HINT}"
        );
        assert_eq!(
            MANIFEST.matches(feature).count(),
            1,
            "`{feature}` in the manifest\n{FIX_HINT}"
        );
        assert!(
            !MANIFEST.contains(&format!("objc2-metal?/{feature}")),
            "`{feature}` is forwarded\n{FIX_HINT}"
        );
    }
    assert!(
        !MANIFEST.contains("MTLBlitPass"),
        "`MTLBlitPass` in the manifest\n{FIX_HINT}"
    );
}

/// `setFragment` の例外の行は、コード本体にちょうど 1 つで、`new_render_pipeline` の中にある。
#[test]
fn the_fragment_function_line_is_only_in_the_render_pipeline_creation() {
    let code: Vec<(usize, &str)> = code_lines().collect();
    let hits: Vec<usize> = (0..code.len())
        .filter(|i| code[*i].1.trim() == FRAGMENT_FUNCTION_LINE)
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "fragment function lines: {hits:?}\n{FIX_HINT}"
    );
    assert_eq!(owner_of(&code, hits[0]), FRAGMENT_FUNCTION_FN, "{FIX_HINT}");
}

/// `copyFromTexture` の行はコード本体にちょうど 1 つで、`encode_target_copy` の中にある。
#[test]
fn the_target_copy_line_is_only_in_the_target_copy_encoding() {
    let code: Vec<(usize, &str)> = code_lines().collect();
    let hits: Vec<usize> = (0..code.len())
        .filter(|i| code[*i].1.contains("copyFromTexture"))
        .collect();
    assert_eq!(hits.len(), 1, "target copy lines: {hits:?}\n{FIX_HINT}");
    assert!(
        code[hits[0]].1.trim().starts_with(TARGET_COPY_LINE),
        "{FIX_HINT}"
    );
    assert_eq!(owner_of(&code, hits[0]), TARGET_COPY_FN, "{FIX_HINT}");
}

/// 製品のビルドの `copy_target_to_buffer` が、表と記録先に触れる前に拒むことを、ソースの文字列で守る。
#[test]
fn backend_metal_target_copy_gate_stays_closed_outside_unit_tests() {
    assert!(
        SOURCE.contains("const TARGET_COPY_ENABLED: bool = cfg!(test);"),
        "render target copies must stay disabled in non-test builds"
    );
    let code: Vec<&str> = code_lines().map(|(_, line)| line.trim()).collect();
    let start = code
        .iter()
        .position(|line| line.starts_with("fn copy_target_to_buffer("))
        .expect("copy_target_to_buffer");
    let find = |what: &str| {
        start
            + code[start..]
                .iter()
                .position(|line| line.contains(what))
                .unwrap_or_else(|| {
                    panic!("`{what}` is not found in or after copy_target_to_buffer")
                })
    };
    let gate = find("if !super::TARGET_COPY_ENABLED {");
    let refusal = find("return graphics_unsupported(\"copy_target_to_buffer\");");
    let table = find("self.lock_buffers()");
    assert!(
        find("self.check_not_lost()?;") < gate && gate < refusal && refusal < table,
        "the product refusal must come after the loss check and before any table"
    );
}

/// 写しの投入が描画先を 0 で埋めるパスを、どの写しよりも前に積み、描画の投入と埋めが中身の印を入れることを、ソースの文字列で守る。
#[test]
fn backend_metal_target_copy_fills_come_before_every_step() {
    let code: Vec<&str> = code_lines().map(|(_, line)| line.trim()).collect();
    let body = |head: &str| {
        let start = code
            .iter()
            .position(|line| line.starts_with(head))
            .unwrap_or_else(|| panic!("`{head}` is not found"));
        let len = code[start + 1..]
            .iter()
            .position(|line| line.starts_with("fn "))
            .expect("next fn");
        code[start..start + 1 + len].concat()
    };
    let in_order = |text: &str, steps: &[&str]| {
        let mut from = 0;
        for step in steps {
            let at = text[from..]
                .find(step)
                .unwrap_or_else(|| panic!("`{step}` is missing or out of order\n{FIX_HINT}"));
            from += at + step.len();
        }
    };
    in_order(
        &body("fn commit_records_inner("),
        &[
            "entry.contents.needs_fill(",
            "encode_target_fill(&buffer, &entry.texture)?;",
            "for step in steps {",
            "encode_target_copy(&encoder, &copy);",
            "subs.pending.insert(sequence,",
            "entry.contents.written(sequence);",
            "buffer.commit();",
        ],
    );
    in_order(
        &body("fn commit_render_inner("),
        &[
            "subs.pending.insert(sequence,",
            "entry.contents.written(sequence);",
            "recording.command_buffer.commit();",
        ],
    );
}

/// render encoder の語の行・`endEncoding`・`setDepthStencilState` の、字句・持ち主・個数が表のとおりである。
#[test]
fn render_encoder_words_sit_only_on_the_fixed_lines_of_the_recorder_creation() {
    let code: Vec<(usize, &str)> = code_lines().collect();
    let mut problems = Vec::new();
    for (text, owner, count) in RENDER_ENCODER_LINES {
        let found: Vec<usize> = (0..code.len())
            .filter(|i| code[*i].1.trim().starts_with(text))
            .collect();
        if found.len() != *count {
            problems.push(format!("`{text}`: {} lines, expected {count}", found.len()));
        }
        for i in found {
            let got = if text == owner {
                text.to_string()
            } else {
                owner_of(&code, i)
            };
            if got != *owner {
                problems.push(format!("`{text}` is in `{got}`, expected `{owner}`"));
            }
        }
    }
    for (no, line) in &code {
        let fixed = RENDER_ENCODER_LINES
            .iter()
            .any(|(text, _, _)| line.trim().starts_with(text));
        if line.to_lowercase().contains("rendercommandencoder") && !fixed {
            problems.push(format!(
                "src/backend_metal.rs:{no}: unexpected `{}`",
                line.trim()
            ));
        }
        if line.contains("setDepthStencilState") && line.trim() != DEPTH_STENCIL_LINE.0 {
            problems.push(format!(
                "src/backend_metal.rs:{no}: unexpected `{}`",
                line.trim()
            ));
        }
    }
    let (text, owner, count) = DEPTH_STENCIL_LINE;
    let found: Vec<usize> = (0..code.len())
        .filter(|i| code[*i].1.trim() == text)
        .collect();
    if found.len() != count {
        problems.push(format!("`{text}`: {} lines, expected {count}", found.len()));
    }
    for i in found {
        let got = owner_of(&code, i);
        if got != owner {
            problems.push(format!("`{text}` is in `{got}`, expected `{owner}`"));
        }
    }
    let ends: Vec<String> = (0..code.len())
        .filter(|i| code[*i].1.contains("endEncoding"))
        .map(|i| owner_of(&code, i))
        .collect();
    for (owner, count) in END_ENCODING_OWNERS {
        let got = ends.iter().filter(|o| *o == owner).count();
        if got != *count {
            problems.push(format!(
                "`endEncoding` in `{owner}`: {got}, expected {count}"
            ));
        }
    }
    if ends.len() != END_ENCODING_OWNERS.iter().map(|(_, c)| c).sum::<usize>() {
        problems.push(format!("`endEncoding` owners: {ends:?}"));
    }
    assert!(problems.is_empty(), "{}\n{FIX_HINT}", problems.join("\n"));
}

/// 描画の header の feature は `graphics` の転送の中だけにあり、objc2-metal の feature の集合はちょうど 6 つである。
#[test]
fn render_headers_are_enabled_only_through_the_graphics_forwarding() {
    for feature in [
        "MTLRenderPass",
        "MTLRenderCommandEncoder",
        "MTLDepthStencil",
    ] {
        let lines: Vec<&str> = MANIFEST.lines().filter(|l| l.contains(feature)).collect();
        assert_eq!(lines.len(), 1, "`{feature}` lines: {lines:?}\n{FIX_HINT}");
        assert!(
            lines[0].trim_start().starts_with("graphics = ["),
            "{FIX_HINT}"
        );
        assert_eq!(
            lines[0]
                .matches(&format!("\"objc2-metal?/{feature}\""))
                .count(),
            1,
            "{FIX_HINT}"
        );
    }
    let graphics = MANIFEST
        .lines()
        .find(|l| l.trim_start().starts_with("graphics = ["))
        .expect("graphics line");
    let mut got: Vec<&str> = graphics
        .split('"')
        .filter_map(|part| part.strip_prefix("objc2-metal?/"))
        .collect();
    got.sort_unstable();
    let mut want = GRAPHICS_OBJC2_FEATURES.to_vec();
    want.sort_unstable();
    assert_eq!(got, want, "{FIX_HINT}");
}

/// `// SAFETY:` で始まるコメントの塊（続く `//` の行を含む）を、行番号付きで集める。
fn safety_comments() -> Vec<(usize, String)> {
    let lines: Vec<&str> = SOURCE.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim_start().starts_with("// SAFETY:") {
            let start = i;
            let mut text = String::new();
            while i < lines.len() && lines[i].trim_start().starts_with("//") {
                text.push_str(lines[i].trim_start());
                text.push('\n');
                i += 1;
            }
            out.push((start + 1, text));
        } else {
            i += 1;
        }
    }
    out
}

/// 関数の定数の設定（`setConstantValue_type_atIndex`）に結びつく `// SAFETY:` を見分ける語句。
const CONSTANT_SAFETY_MARKER: &str = "setConstantValue_type_atIndex";

/// 関数の定数の設定の `// SAFETY:` が含んでいなければならない、根拠の語句。
const CONSTANT_SAFETY_RATIONALE: &[&str] = &["局所", "アラインメント", "長さ", "直前で"];

/// テクスチャの記述子を作る呼び出しに結びつく `// SAFETY:` を見分ける語句。
const DESCRIPTOR_SAFETY_MARKER: &str = "texture2DDescriptorWithPixelFormat_width_height_mipmapped";

/// 記述子を作る呼び出しの `// SAFETY:` が含んでいなければならない、根拠の語句。
const DESCRIPTOR_SAFETY_RATIONALE: &[&str] = &["幅と高さ", "定数", "この関数の中だけ"];

/// 取り込み・取り出しの device の要る試験の部品の `// SAFETY:` を見分ける語句。
/// 試験の部品は `native_handles_device_tests` の中にだけ 5 件あり、本体の `// SAFETY:` の数え上げからは外す。
const NATIVE_HANDLES_TEST_SAFETY_MARKER: &str = "試験の部品:";

/// ネイティブのテクスチャの retain に結びつく `// SAFETY:` を見分ける語句（`contents()` の外）。
const NATIVE_TEXTURE_SAFETY_MARKER: &str = "Retained::retain";

/// ネイティブのテクスチャの retain の `// SAFETY:` が含んでいなければならない、根拠の語句。
const NATIVE_TEXTURE_SAFETY_RATIONALE: &[&str] =
    &["null でない", "# Safety", "1 回だけ", "release"];

/// `create_texture` の記述子へ値を渡す呼び出しに結びつく `// SAFETY:` を見分ける語句。
const TEXTURE_PLAN_SAFETY_MARKER: &str = "texture_plan";

/// `create_texture` の記述子へ値を渡す呼び出しの `// SAFETY:` が含んでいなければならない、根拠の語句。
const TEXTURE_PLAN_SAFETY_RATIONALE: &[&str] = &[
    "validate_texture_descriptor",
    "1 以上・上限以下",
    "try_from",
    "この関数の中だけ",
];

/// 問合せの組の標本の入れ物の記述子へ個数を渡す呼び出しに結びつく `// SAFETY:` を見分ける語句。
const COUNTER_SAMPLE_SAFETY_MARKER: &str = "MTLCounterSampleBufferDescriptor";

/// 標本の入れ物の記述子へ個数を渡す呼び出しの `// SAFETY:` が含んでいなければならない、根拠の語句。
const COUNTER_SAMPLE_SAFETY_RATIONALE: &[&str] =
    &["validate_query_set_count", "1 以上", "この関数の中だけ"];

/// 投入の完了の後に標本の入れ物を CPU から読む呼び出しに結びつく `// SAFETY:` を見分ける語句と、含んでいなければならない根拠の語句。
const CPU_RESOLVE_SAFETY: (&str, &[&str]) = (
    "resolveCounterRange",
    &[
        "validate_query_resolve",
        "sampleCount()",
        "settled_state",
        "settle_unsettled_resolves",
        "resolve_dependency_sequences",
    ],
);

/// 描画のパイプラインの記述子から色の添え物を取る呼び出しに結びつく `// SAFETY:` を見分ける語句。
const COLOR_ATTACHMENT_SAFETY_MARKER: &str = "objectAtIndexedSubscript";

/// 色の添え物を取る呼び出しの `// SAFETY:` が含んでいなければならない、根拠の語句。
const COLOR_ATTACHMENT_SAFETY_RATIONALE: &[&str] = &[
    "定数の 0",
    "Metal Feature Set Tables",
    "範囲に入る",
    "この関数の中だけ",
];

/// compute encoder へ設定する 3 つの呼び出しの印と、それぞれの `// SAFETY:` が含んでいなければならない語句。
/// blit encoder へのコピーの印も同じ形で持つ。
const ENCODER_SAFETY: &[(&str, &[&str])] = &[
    (
        "setBuffer_offset_atIndex",
        &[
            "Retained",
            "offset",
            "index",
            "CPU は読み書きしない",
            "使った投入がすべて完了していること",
        ],
    ),
    ("setBytes_length_atIndex", &["index", "長さ"]),
    ("setThreadgroupMemoryLength_atIndex", &["index", "長さ"]),
    (
        "copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size",
        &[
            "Retained",
            "validate_buffer_range",
            "別のバッファ",
            "4 の倍数",
            "CPU は読み書きせず",
            "in_flight",
            "check_not_in_use",
            "使った投入がすべて完了していること",
        ],
    ),
    (
        "copyFromTexture_sourceSlice",
        &[
            "Retained",
            "幅と高さと同じ",
            "validate_copy_target_to_buffer",
            "確保した長さちょうど",
            "TARGET_COPY_ALIGN",
            "画素のバイト数の倍数",
            "識別子と世代",
            "CPU は読み書きせず",
            "in_flight",
            "check_not_in_use",
            "使った投入がすべて完了していること",
        ],
    ),
    (
        "dispatchThreadgroupsWithIndirectBuffer_indirectBufferOffset_threadsPerThreadgroup",
        &[
            "Retained",
            "4 の倍数",
            "`offset + 12` は確保の長さ以下",
            "識別子と世代",
            "どのビット列も",
            "値は CPU では照らさない",
            "`u32::MAX` の device でだけ",
            "CPU は読み書きせず",
            "in_flight",
            "DISPATCH_EXECUTION_ENABLED",
        ],
    ),
];

/// 描画の記録の 3 つの呼び出しの印と、それぞれの `// SAFETY:` が含んでいなければならない語句。
const DRAW_SAFETY: &[(&str, &[&str])] = &[
    (
        "setVertexBuffer_offset_atIndex",
        &[
            "Retained",
            "記録先が保持",
            "0〜30",
            "表の錠",
            "RENDER_EXECUTION_ENABLED",
            "確かめていない",
        ],
    ),
    (
        "setVertexBytes_length_atIndex",
        &["長さ 1〜4096", "0〜30", "コピー", "表の錠"],
    ),
    (
        "drawPrimitives_vertexStart_vertexCount",
        &[
            "検査済みの範囲",
            "RENDER_EXECUTION_ENABLED",
            "確かめていない",
            "表の錠",
        ],
    ),
];

/// 標本の取り先の設定の 3 つの呼び出しの印と、それぞれの `// SAFETY:` が含んでいなければならない語句。
const SAMPLE_ATTACHMENT_SAFETY: &[(&str, &[&str])] = &[
    (
        "setStartOfEncoderSampleIndex",
        &[
            "組の個数より小さい",
            "識別子と世代",
            "in_flight",
            "この関数の中で",
        ],
    ),
    (
        "setEndOfEncoderSampleIndex",
        &["MTLCounterDontSample", "定数"],
    ),
    ("標本の取り先の添字 0", &["定数", "範囲に入る"]),
];

/// 描画先のテクスチャの記述子へ幅と高さを渡す 2 つの呼び出しの印と、それぞれの `// SAFETY:` が含んでいなければならない語句。
const TARGET_DESCRIPTOR_SAFETY: &[(&str, &[&str])] = &[
    ("setWidth", &["offscreen_target_plan", "1 以上", "上限以下"]),
    (
        "setHeight",
        &["offscreen_target_plan", "1 以上", "上限以下"],
    ),
];

// TASK-323 のポインタ。
/// 対応付けたビューを作る 2 つの `// SAFETY:` の印と、それぞれが含んでいなければならない語句。
const MAPPED_VIEW_SAFETY_MARKER: &str = "`lend_view`";
const MAPPED_VIEW_SAFETY: &[&[&str]] = &[
    &[
        "shared の storage と照らした",
        "確保の大きさを超えない",
        "初期化済み",
        "書き込み用のビューは貸さず",
        "投入は拒み",
        "投入が全部終わった後に完了",
        "回収の点へ遅らせる",
        "`keep_lent_memory`",
        "device の借用に結ぶ",
    ],
    &[
        "同じバッファのほかのビューは",
        "貸さない",
        "GPU も読み書きしない",
        "`MaybeUninit<u8>`",
    ],
];

#[test]
fn backend_metal_mapped_view_safety_comments_state_who_else_may_touch_the_memory() {
    let found: Vec<String> = safety_comments()
        .iter()
        .map(|(_, text)| flatten(text))
        .filter(|flat| flat.contains(MAPPED_VIEW_SAFETY_MARKER))
        .collect();
    assert_eq!(found.len(), MAPPED_VIEW_SAFETY.len(), "{FIX_HINT}");
    for (flat, phrases) in found.iter().zip(MAPPED_VIEW_SAFETY) {
        for phrase in *phrases {
            assert!(flat.contains(phrase), "missing `{phrase}`\n{FIX_HINT}");
        }
    }
}

/// コメントの記号と改行を除いてつなぐ（行末の折り返しをまたぐ語句を拾えるようにする）。
fn flatten(text: &str) -> String {
    text.lines()
        .map(|l| l.trim_start_matches('/').trim())
        .collect()
}

#[test]
fn backend_metal_contents_safety_comments_state_the_completed_submission_rationale() {
    let comments = safety_comments();
    let contents: Vec<_> = comments
        .iter()
        .filter(|(_, text)| {
            let flat = flatten(text);
            !flat.contains(MAPPED_VIEW_SAFETY_MARKER)
                && !flat.contains(CONSTANT_SAFETY_MARKER)
                && !flat.contains(DESCRIPTOR_SAFETY_MARKER)
                && !flat.contains(TEXTURE_PLAN_SAFETY_MARKER)
                && !flat.contains(NATIVE_TEXTURE_SAFETY_MARKER)
                && !flat.contains(NATIVE_HANDLES_TEST_SAFETY_MARKER)
                && !(flat.contains(COLOR_ATTACHMENT_SAFETY_MARKER)
                    && !flat.contains("標本の取り先の添字 0"))
                && !flat.contains(COUNTER_SAMPLE_SAFETY_MARKER)
                && !flat.contains(CPU_RESOLVE_SAFETY.0)
                && !ENCODER_SAFETY
                    .iter()
                    .any(|(marker, _)| flat.contains(marker))
                && !TARGET_DESCRIPTOR_SAFETY
                    .iter()
                    .any(|(marker, _)| flat.contains(marker))
                && !SAMPLE_ATTACHMENT_SAFETY
                    .iter()
                    .any(|(marker, _)| flat.contains(marker))
                && !DRAW_SAFETY.iter().any(|(marker, _)| flat.contains(marker))
        })
        .collect();
    assert_eq!(
        contents.len(),
        2,
        "expected exactly the two `// SAFETY:` comments around `contents()`"
    );
    let mut misses = Vec::new();
    for (no, text) in &contents {
        let flat = flatten(text);
        if !flat.contains("contents()") {
            misses.push(format!(
                "src/backend_metal.rs:{no}: a SAFETY comment is neither around `contents()` nor for a known encoder call"
            ));
        }
        for phrase in SAFETY_RATIONALE {
            if !flat.contains(phrase) {
                misses.push(format!(
                    "src/backend_metal.rs:{no}: missing `{phrase}` in the SAFETY comment"
                ));
            }
        }
    }
    assert!(
        misses.is_empty(),
        "the SAFETY comments lost the completed-submission rationale:\n{}\n{FIX_HINT}",
        misses.join("\n")
    );
}

#[test]
fn backend_metal_encoder_safety_comments_state_the_cpu_side_preconditions() {
    let comments = safety_comments();
    let mut misses = Vec::new();
    for (marker, phrases) in ENCODER_SAFETY {
        let matching: Vec<_> = comments
            .iter()
            .filter(|(_, text)| flatten(text).contains(marker))
            .collect();
        if matching.len() != 1 {
            misses.push(format!(
                "expected exactly one `// SAFETY:` comment for `{marker}`, found {}",
                matching.len()
            ));
            continue;
        }
        let (no, text) = matching[0];
        let flat = flatten(text);
        if flat.contains("contents()") {
            misses.push(format!(
                "src/backend_metal.rs:{no}: the `{marker}` SAFETY must not mention `contents()`"
            ));
        }
        for phrase in *phrases {
            if !flat.contains(phrase) {
                misses.push(format!(
                    "src/backend_metal.rs:{no}: missing `{phrase}` in the `{marker}` SAFETY comment"
                ));
            }
        }
    }
    assert!(
        misses.is_empty(),
        "the encoder SAFETY comments lost their preconditions:\n{}\n{FIX_HINT}",
        misses.join("\n")
    );
}

#[test]
fn backend_metal_target_descriptor_safety_comments_state_the_validated_size() {
    let comments = safety_comments();
    let mut misses = Vec::new();
    for (marker, phrases) in TARGET_DESCRIPTOR_SAFETY {
        let matching: Vec<_> = comments
            .iter()
            .filter(|(_, text)| flatten(text).contains(marker))
            .collect();
        if matching.len() != 1 {
            misses.push(format!(
                "expected exactly one `// SAFETY:` comment for `{marker}`, found {}",
                matching.len()
            ));
            continue;
        }
        let (no, text) = matching[0];
        let flat = flatten(text);
        if flat.contains("contents()") {
            misses.push(format!(
                "src/backend_metal.rs:{no}: the `{marker}` SAFETY must not mention `contents()`"
            ));
        }
        for phrase in *phrases {
            if !flat.contains(phrase) {
                misses.push(format!(
                    "src/backend_metal.rs:{no}: missing `{phrase}` in the `{marker}` SAFETY comment"
                ));
            }
        }
    }
    assert!(
        misses.is_empty(),
        "the target descriptor SAFETY comments lost their preconditions:\n{}",
        misses.join("\n")
    );
}

/// 標本の入れ物を CPU から読む呼び出しの `// SAFETY:` は 1 つだけで、読む前に投入の完了を待つ根拠を保つ。
#[test]
fn backend_metal_cpu_resolve_safety_comment_keeps_its_rationale() {
    let (marker, phrases) = CPU_RESOLVE_SAFETY;
    let comments = safety_comments();
    let found: Vec<_> = comments
        .iter()
        .filter(|(_, text)| flatten(text).contains(marker))
        .collect();
    assert_eq!(
        found.len(),
        1,
        "expected exactly one `// SAFETY:` comment for `{marker}`"
    );
    let mut misses = Vec::new();
    for (no, text) in &found {
        let flat = flatten(text);
        if flat.contains("contents()") {
            misses.push(format!(
                "src/backend_metal.rs:{no}: the `{marker}` SAFETY must not mention `contents()`"
            ));
        }
        for phrase in phrases {
            if !flat.contains(phrase) {
                misses.push(format!(
                    "src/backend_metal.rs:{no}: missing `{phrase}` in the `{marker}` SAFETY comment"
                ));
            }
        }
    }
    assert!(
        misses.is_empty(),
        "the CPU resolve SAFETY comment lost its rationale:\n{}",
        misses.join("\n")
    );
}

#[test]
fn backend_metal_constant_safety_comment_keeps_its_rationale() {
    let comments = safety_comments();
    let constant: Vec<_> = comments
        .iter()
        .filter(|(_, text)| flatten(text).contains(CONSTANT_SAFETY_MARKER))
        .collect();
    assert_eq!(
        constant.len(),
        1,
        "expected exactly one `// SAFETY:` comment for `{CONSTANT_SAFETY_MARKER}`"
    );
    let mut constant_misses = Vec::new();
    for (no, text) in &constant {
        let flat = flatten(text);
        if flat.contains("contents()") {
            constant_misses.push(format!(
                "src/backend_metal.rs:{no}: the constant SAFETY must not mention `contents()`"
            ));
        }
        for phrase in CONSTANT_SAFETY_RATIONALE {
            if !flat.contains(phrase) {
                constant_misses.push(format!(
                    "src/backend_metal.rs:{no}: missing `{phrase}` in the constant SAFETY comment"
                ));
            }
        }
    }
    assert!(
        constant_misses.is_empty(),
        "the constant SAFETY comment lost its rationale:\n{}",
        constant_misses.join("\n")
    );
}

#[test]
fn backend_metal_descriptor_safety_comment_keeps_its_rationale() {
    let comments = safety_comments();
    let descriptor: Vec<_> = comments
        .iter()
        .filter(|(_, text)| flatten(text).contains(DESCRIPTOR_SAFETY_MARKER))
        .collect();
    assert_eq!(
        descriptor.len(),
        1,
        "expected exactly one `// SAFETY:` comment for `{DESCRIPTOR_SAFETY_MARKER}`"
    );
    let mut misses = Vec::new();
    for (no, text) in &descriptor {
        let flat = flatten(text);
        if flat.contains("contents()") {
            misses.push(format!(
                "src/backend_metal.rs:{no}: the descriptor SAFETY must not mention `contents()`"
            ));
        }
        for phrase in DESCRIPTOR_SAFETY_RATIONALE {
            if !flat.contains(phrase) {
                misses.push(format!(
                    "src/backend_metal.rs:{no}: missing `{phrase}` in the descriptor SAFETY comment"
                ));
            }
        }
    }
    assert!(
        misses.is_empty(),
        "the descriptor SAFETY comment lost its rationale:\n{}",
        misses.join("\n")
    );
}

#[test]
fn backend_metal_native_texture_safety_comment_keeps_its_rationale() {
    let comments = safety_comments();
    let native: Vec<_> = comments
        .iter()
        .filter(|(_, text)| {
            let flat = flatten(text);
            flat.contains(NATIVE_TEXTURE_SAFETY_MARKER) && flat.contains("MTLTexture")
        })
        .collect();
    assert_eq!(
        native.len(),
        1,
        "expected exactly one `// SAFETY:` comment for `{NATIVE_TEXTURE_SAFETY_MARKER}` on `MTLTexture`"
    );
    let mut misses = Vec::new();
    for (no, text) in &native {
        let flat = flatten(text);
        if flat.contains("contents()") {
            misses.push(format!(
                "src/backend_metal.rs:{no}: the native texture SAFETY must not mention `contents()`"
            ));
        }
        for phrase in NATIVE_TEXTURE_SAFETY_RATIONALE {
            if !flat.contains(phrase) {
                misses.push(format!(
                    "src/backend_metal.rs:{no}: missing `{phrase}` in the native texture SAFETY comment"
                ));
            }
        }
    }
    assert!(
        misses.is_empty(),
        "the native texture SAFETY comment lost its rationale:\n{}",
        misses.join("\n")
    );
}

#[test]
fn backend_metal_native_buffer_safety_comment_keeps_its_rationale() {
    let comments = safety_comments();
    let native: Vec<_> = comments
        .iter()
        .filter(|(_, text)| {
            let flat = flatten(text);
            flat.contains(NATIVE_TEXTURE_SAFETY_MARKER) && flat.contains("MTLBuffer")
        })
        .collect();
    assert_eq!(
        native.len(),
        1,
        "expected exactly one `// SAFETY:` comment for `{NATIVE_TEXTURE_SAFETY_MARKER}` on `MTLBuffer`"
    );
    let mut misses = Vec::new();
    for (no, text) in &native {
        let flat = flatten(text);
        if flat.contains("contents()") {
            misses.push(format!(
                "src/backend_metal.rs:{no}: the native buffer SAFETY must not mention `contents()`"
            ));
        }
        for phrase in ["null でない", "# Safety", "1 回だけ", "release"] {
            if !flat.contains(phrase) {
                misses.push(format!(
                    "src/backend_metal.rs:{no}: missing `{phrase}` in the native buffer SAFETY comment"
                ));
            }
        }
    }
    assert!(
        misses.is_empty(),
        "the native buffer SAFETY comment lost its rationale:\n{}",
        misses.join("\n")
    );
}

/// 製品のビルドで、バッファのコピーとクリアだけの投入のほかを拒む門が残っていることを、ソースの文字列で守る。
/// 外すときは、カーネルが触る範囲を保証する仕組みと、それを確かめる試験を同じ変更で入れる。
#[test]
fn backend_metal_dispatch_execution_gate_stays_closed_outside_unit_tests() {
    assert!(
        SOURCE.contains("const DISPATCH_EXECUTION_ENABLED: bool = cfg!(test);"),
        "dispatch execution must stay disabled in non-test builds"
    );
    assert!(
        SOURCE.contains(
            "if !DISPATCH_EXECUTION_ENABLED && !only_buffer_copies_and_clears(records) {"
        ),
        "commit_records must reject everything but buffer copies and clears while the gate is closed"
    );
}

/// 製品のビルドで走らせてよい出どころの一覧が空で、投入の照らしがそれを使うことを、ソースの文字列で守る。
/// 出どころは、feature `hot-reload` のビルドでは記録した番号の成果物から、ほかのビルドでは識別子の表から引く。
#[test]
fn backend_metal_no_pipeline_origin_runs_in_product_builds() {
    assert!(
        SOURCE.contains("const PRODUCT_RUNNABLE_ORIGINS: &[PipelineOrigin] = &[];"),
        "no pipeline origin may run in non-test builds"
    );
    let code = compact_code();
    for line in [
        "check_pipeline_origins(used.map(DispatchRecord::run_key),|key|pipelines.origin_of(key),PRODUCT_RUNNABLE_ORIGINS,)?;",
        "fnrun_key(&self)->RunKey{#[cfg(feature=\"hot-reload\")]{self.artifact}#[cfg(not(feature=\"hot-reload\"))]{self.pipeline}}",
        "fnorigin_of(&self,key:RunKey)->Option<PipelineOrigin>{self.artifacts.get(key).map(|artifact|artifact.origin)}",
        "fnorigin_of(&self,key:RunKey)->Option<PipelineOrigin>{self.origins.get(&key).copied()}",
    ] {
        assert_eq!(
            code.matches(line).count(),
            1,
            "commit_records must look up the origin of every recorded pipeline: {line}"
        );
    }
}

/// 字句の空白を除いた、コード本体の 1 つの文字列。
fn compact_code() -> String {
    code_lines()
        .flat_map(|(_, line)| line.chars())
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// WGSL を MSL にする変換の口は、単体試験のほかのビルドでは `wgsl_translator_of` で、`Wgsl` だけに `translate_to_msl` を返す。
/// 作る操作は、受けた入力の種類をそのまま口へ渡す。
#[test]
fn backend_metal_wgsl_translator_takes_only_the_plain_wgsl_input_outside_unit_tests() {
    let code = compact_code();
    for (line, count) in [
        (
            "fnwgsl_translator(&self,kind:PipelineInputKind)->Option<super::WgslToMsl>{\
                #[cfg(test)]{let_=kind;self.wgsl_translator}#[cfg(not(test))]{super::wgsl_translator_of(kind)}}",
            1,
        ),
        (
            "fnwgsl_translator_of(kind:PipelineInputKind)->Option<WgslToMsl>{\
                matchkind{PipelineInputKind::Wgsl=>Some(translate_to_msl),_=>None,}}",
            1,
        ),
        (
            "with_msl_input(self.wgsl_translator(input.kind()),&input,",
            3,
        ),
        ("self.wgsl_translator(", 3),
    ] {
        assert_eq!(code.matches(line).count(), count, "{line}");
    }
}

/// core の変換を呼ぶ口は `translate_to_msl` だけで、範囲の検査の有無は `WgslWithOptions` の選択から届く（`Wgsl` の選択は既定）。表に置く名前は、WGSL から作ったものでは WGSL の名前である。
#[test]
fn backend_metal_wgsl_translation_follows_the_selection() {
    let code = compact_code();
    for line in [
        "fntranslate_to_msl(validated:&ValidatedCompute,bounds_checks:bool,)->Result<TranslatedMsl,&'staticstr>{\
            let(source,entry_point,lengths)=fandhe_silicon_core::wgsl::__backend_translate_msl(validated,bounds_checks)?;",
        "PipelineInput::Wgsl{source,entry_point,}=>Some((source,entry_point,WgslOptions::new())),\
            PipelineInput::WgslWithOptions{source,entry_point,options,}=>Some((source,entry_point,options)),_=>None,",
        "letmsl=translate(&validated,bounds_checks).map_err(rejected)?;",
        "fnentry_name_of(function:&ProtocolObject<dynMTLFunction>,wgsl:Option<&WgslDispatch>,)->String{\
            matchwgsl{Some(wgsl)=>wgsl.entry_point.clone(),None=>function.name().to_string(),}}",
        "letentry_name=Self::entry_name_of(function,wgsl.as_ref());",
        "pipelines.entry_names.insert(id,entry_name);",
        // device の要る試験の、範囲の検査なしの投入は、選択つきの入力で作る。
        "letchecks=ShaderRuntimeChecks::checked().with_bounds_checks(false);\
            run_outside(Some(WgslOptions::new().with_runtime_checks(checks)),outside_one_thread_at_a_time(),",
        "record(&device,&mutencoder,&case,options,&buffers,REACH);",
        "letpipeline=create(device,case.computation,options,count).expect(\"pipeline\");",
        "Some(options)=>PipelineInput::WgslWithOptions{source,entry_point,options,},",
    ] {
        assert_eq!(code.matches(line).count(), 1, "{line}");
    }
    // core の変換の呼び出しは上の 1 つだけ。
    assert_eq!(code.matches("__backend_translate_msl").count(), 1);
}

/// `Wgsl` の診断は、ロストの照らしの後に `wgsl_diagnostics` の値をそのまま返し、変換の口とコンパイルに進まない。
#[test]
fn backend_metal_wgsl_diagnostics_return_before_the_compilation() {
    let expected = "self.check_not_lost()?;ifletPipelineInput::Wgsl{source,entry_point,}=input\
                    {returnwgsl_diagnostics(source,entry_point,layout,self);}\
                    let(source,entry_point)=classify_for_diagnostics(&input)?;";
    assert_eq!(compact_code().matches(expected).count(), 1);
}

/// 要求つきの生成は、変換の前の照らしと、変換した後の受け付けの両方へ同じ要求を渡す。
#[test]
fn backend_metal_wgsl_requirements_are_checked_before_the_translation() {
    let code = compact_code();
    for line in [
        "with_msl_input(self.wgsl_translator(input.kind()),&input,layout,self,requirements,|input,wgsl|{\
            let(_,merged)=accept_compute_request(self,input,layout,requirements)?;",
        "__backend_check_wgsl_options(&options)?;check_unique_slots(&layout.slots)?;\
            check_requirements(caps,&merge_requirements(&[],requirements)?)?;\
            letbounds_checks=options.runtime_checks.bounds_checks();\
            let(msl,wgsl)=translate_wgsl(translate,source,entry_point,bounds_checks,layout,caps)?;",
    ] {
        assert_eq!(code.matches(line).count(), 1, "{line}");
    }
}

/// 記録の本体は束縛を全部残して渡す物に印を付け、投入の組み立ては印の付いた物だけを encoder の設定に回し、宣言の照らしは
/// カーネルに渡す番号だけを比べる。
#[test]
fn backend_metal_wgsl_passes_only_the_used_slots() {
    let code = compact_code();
    for line in [
        "let(recorded,constants)=record_arguments(bindings,args.bindings,consts,wgsl.as_deref())?;\
            letrecord=DispatchRecord{pipeline:pipeline.__backend_id(),\
            #[cfg(feature=\"hot-reload\")]artifact:run_key,bindings:recorded,constants,",
        "letpassed=passed_bindings(&record.bindings,|id|{buffers.map.get(&id).map(|entry|&entry.buffer)})?;",
        "for(buffer,offset,slot)inpassed{bindings.push((buffer.clone(),to_usize(offset)?,to_usize(slot)?));}",
        "check_reflected_operands(&declared_for_kernel(declared,wgsl.as_ref()),\
            &reflection_without_lengths(reflection,wgsl.as_ref()),)?;",
    ] {
        assert_eq!(code.matches(line).count(), 1, "{line}");
    }
}

/// WGSL から作ったパイプラインの投入の照らしは、作る操作が表へ渡し、dispatch の記録の 1 つの本体が記録の前に呼ぶ。
#[test]
fn backend_metal_wgsl_dispatch_check_runs_before_the_recording() {
    let code = compact_code();
    for line in [
        "self.build_pipeline(input,layout,state_of,|state,function,wgsl|{\
            self.register_pipeline_entry(state,function,layout,origin,wgsl,validated)})",
        "letstate=state_of(&function)?;place(state,&function,wgsl)",
        "self.build_pipeline_checked(input,layout,declared,reflect,|state,function,wgsl|{\
            self.register_pipeline(state,function,layout,wgsl,validated)},)",
        "&reflection_without_lengths(reflection,wgsl.as_ref()),)?;place(state,&function,wgsl)",
        "self.register_pipeline_requiring(state,&function,layout,merged,wgsl)",
        "self.register_pipeline_entry(state,function,layout,PipelineOrigin::Caller,wgsl,validated,)",
        "self.register_pipeline_entry(state,function,layout,PipelineOrigin::Caller,wgsl,false,)",
        "letentry=(state,Arc::new(layout.clone()),wgsl.map(Arc::new));",
        "pipelines.map.insert(id,entry);",
        "self.create_pipeline_of(input,layout,PipelineOrigin::Caller,None)",
        "self.create_pipeline_of(input,layout,PipelineOrigin::Caller,cache)?;",
        "self.record_dispatch(encoder,pipeline,bindings,consts,DispatchSize::Direct(dispatch_dims),",
        "self.record_dispatch(encoder,pipeline,bindings,consts,DispatchSize::Indirect{",
        "fnrecord_dispatch(",
        "letrecord=DispatchRecord{",
    ] {
        assert_eq!(code.matches(line).count(), 1, "{line}");
    }
    let start = code.find("fnrecord_dispatch(").expect("record_dispatch");
    let find = |what: &str| {
        start
            + code[start..]
                .find(what)
                .unwrap_or_else(|| panic!("`{what}` is not found after record_dispatch"))
    };
    let taken = find(
        "letSome((run_key,(state,layout,wgsl)))=\
            pipelines.record_use(encoder.__backend_id(),pipeline.__backend_id())else{",
    );
    let checked = find(
        "check_dispatch_args(&args)?;ifletSome(wgsl)=wgsl.as_deref(){check_wgsl_dispatch(&args,wgsl)?;}",
    );
    let built = find("letrecord=DispatchRecord{");
    let recorded = find("self.open.record(encoder.__backend_id(),record)?;");
    assert!(taken < checked && checked < built && built < recorded);
}

/// 投入は、投入済みの表と、使うバッファの使っている投入の組への登録を、コマンドバッファの確定より前に行う。
#[test]
fn backend_metal_submission_is_registered_before_the_commit() {
    let code: Vec<&str> = code_lines().map(|(_, line)| line.trim()).collect();
    let start = code
        .iter()
        .position(|line| line.starts_with("fn commit_records("))
        .expect("commit_records");
    let find = |from: usize, what: &str| {
        from + code[from..]
            .iter()
            .position(|line| line.contains(what))
            .unwrap_or_else(|| panic!("`{what}` is not found in or after commit_records"))
    };
    let pending = find(start, "subs.pending.insert(sequence,");
    let uses = find(pending, ".add(sequence,");
    let commit = find(start, "buffer.commit();");
    let end = find(start, "Ok(SubmitToken::__backend_new(generation, sequence,");
    assert!(
        pending < uses && uses < commit && commit < end,
        "register before commit: pending {pending}, uses {uses}, commit {commit}, end {end}\n{FIX_HINT}"
    );
}

/// 描画の投入は、単体試験のビルドの外では、記録先を捨てて閉じるだけで `Unsupported` を返し、確定へ進む呼び出しは 1 か所だけである。
#[test]
fn backend_metal_render_execution_gate_stays_closed_outside_unit_tests() {
    assert!(
        SOURCE.contains("const RENDER_EXECUTION_ENABLED: bool = cfg!(test);"),
        "render execution must stay disabled in non-test builds"
    );
    let body: String = code_lines()
        .flat_map(|(_, line)| line.chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    let head = "fnsubmit_render(&self,mutencoder:RenderEncoder,wait:&[ImportedSemaphoreHandle],)\
                ->Result<SubmitToken,ContractError>{if!super::RENDER_EXECUTION_ENABLED{\
                drop(encoder);self.close_discarded_render_encoders();\
                returngraphics_unsupported(\"submit_render\");}";
    assert_eq!(
        body.matches(head).count(),
        1,
        "submit_render must only discard the recording and return Unsupported while the gate is closed"
    );
    assert_eq!(
        body.matches("self.commit_render(").count(),
        1,
        "commit_render must be reached from submit_render only"
    );
}

/// 捨てられた描画の記録先は、command buffer を作る 3 か所より前と、解放の回収の先頭で閉じる。記録先は hook を持つ。
#[test]
fn backend_metal_discarded_recordings_are_closed_before_each_command_buffer() {
    const CLOSE: &str = "self.close_discarded_render_encoders();";
    let code: Vec<(usize, &str)> = code_lines().collect();
    let owners = |word: &str| -> Vec<String> {
        (0..code.len())
            .filter(|i| code[*i].1.contains(word))
            .map(|i| owner_of(&code, i))
            .collect()
    };
    assert_eq!(
        owners(".commandBuffer()"),
        [
            "fn commit_records_inner(",
            "fn new_render_recording(",
            "fn fill_zero_on_gpu(",
        ],
        "close the discarded recordings before every new command buffer"
    );
    assert_eq!(
        owners(CLOSE),
        [
            "fn commit_records(",
            "fn release_finished(",
            "fn new_render_recording(",
            "fn submit_render(",
            "fn fill_zero_on_gpu(",
        ]
    );
    // 記録先は、捨てたことを知らせる hook を渡して作る（`fn encoder(` は単体試験の補助）。
    assert_eq!(
        owners("RenderEncoder::__backend_new_shared("),
        ["fn encoder(", "fn new_render_recording("]
    );
    let body: String = code
        .iter()
        .flat_map(|(_, line)| line.chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    for (function, next) in [
        ("fncommit_records(", "self.commit_records_inner("),
        ("fnrelease_finished(", "self.lock_buffers()"),
        ("fnnew_render_recording(", ".commandBuffer()"),
        ("fnfill_zero_on_gpu(", ".commandBuffer()"),
    ] {
        let start = body.find(function).expect(function);
        let close = body[start..].find(CLOSE).expect(CLOSE);
        let next_at = body[start..].find(next).expect(next);
        assert!(close < next_at, "{function}: `{CLOSE}` must come first");
    }
}

/// 開いている記録先の数は、捨てられた記録先を閉じた後、Metal の物を作る前に照らす。表に入れる所は 1 か所だけである。
#[test]
fn backend_metal_open_recordings_are_counted_before_anything_is_created() {
    let body: String = code_lines()
        .flat_map(|(_, line)| line.chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    let head = "->Result<RenderEncoder,ContractError>{self.close_discarded_render_encoders();\
                check_render_encoder_room(op,&self.lock_render_encoders())?;\
                letdescriptor=MTLRenderPassDescriptor::new();";
    assert_eq!(body.matches(head).count(), 1);
    assert_eq!(
        body.matches("self.lock_render_encoders().try_insert(")
            .count(),
        1
    );
}

/// 描画の投入も、生存の照らし、投入済みの表と使っている投入の組への登録、確定の順で行う。
#[test]
fn backend_metal_render_submission_is_registered_before_the_commit() {
    let code: Vec<&str> = code_lines().map(|(_, line)| line.trim()).collect();
    let start = code
        .iter()
        .position(|line| line.starts_with("fn commit_render_inner("))
        .expect("commit_render_inner");
    let stop = start
        + 1
        + code[start + 1..]
            .iter()
            .position(|line| line.starts_with("fn "))
            .unwrap_or(code.len() - start - 1);
    let body: String = code[start..stop]
        .iter()
        .flat_map(|line| line.chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    let steps = [
        "super::check_render_buffers(",
        "super::check_render_targets(",
        "subs.pending.insert(sequence,",
        "foridin&buffer_ids{ifletSome(entry)=buffers.map.get_mut(id){entry.in_flight.add(sequence,",
        "foridin&recording.used_targets{ifletSome(entry)=targets.map.get_mut(id){entry.in_flight.add(sequence,",
        "recording.command_buffer.commit();",
        "self.commit_or_hold(&recording.command_buffer);",
        "Ok(SubmitToken::__backend_new(generation,sequence,",
    ];
    let mut from = 0;
    for step in steps {
        let at = body[from..]
            .find(step)
            .unwrap_or_else(|| panic!("`{step}` is missing or out of order\n{FIX_HINT}"));
        from += at + step.len();
    }
}

#[test]
fn backend_metal_native_handles_test_safety_comments_stay_in_the_test_module() {
    let module_start = SOURCE
        .lines()
        .position(|line| {
            line.trim_start()
                .starts_with("mod native_handles_device_tests")
        })
        .expect("native_handles_device_tests")
        + 1;
    // module は 4 スペースの字下げで置かれ、同じ字下げの `}` だけの行で閉じる。
    let module_end = SOURCE
        .lines()
        .enumerate()
        .skip(module_start)
        .find(|(_, line)| *line == "    }")
        .map(|(index, _)| index + 1)
        .expect("end of native_handles_device_tests");
    let comments = safety_comments();
    let parts: Vec<_> = comments
        .iter()
        .filter(|(_, text)| flatten(text).contains(NATIVE_HANDLES_TEST_SAFETY_MARKER))
        .collect();
    assert_eq!(
        parts.len(),
        5,
        "expected exactly five `// SAFETY:` comments for `{NATIVE_HANDLES_TEST_SAFETY_MARKER}`"
    );
    let misses: Vec<String> = parts
        .iter()
        .filter(|(no, _)| !(module_start..module_end).contains(no))
        .map(|(no, _)| {
            format!("src/backend_metal.rs:{no}: a test part SAFETY comment is outside `native_handles_device_tests`")
        })
        .collect();
    assert!(misses.is_empty(), "{}", misses.join("\n"));
}

#[test]
fn backend_metal_texture_plan_safety_comment_keeps_its_rationale() {
    let comments = safety_comments();
    let plan: Vec<_> = comments
        .iter()
        .filter(|(_, text)| flatten(text).contains(TEXTURE_PLAN_SAFETY_MARKER))
        .collect();
    assert_eq!(
        plan.len(),
        1,
        "expected exactly one `// SAFETY:` comment for `{TEXTURE_PLAN_SAFETY_MARKER}`"
    );
    let mut misses = Vec::new();
    for (no, text) in &plan {
        let flat = flatten(text);
        if flat.contains("contents()") {
            misses.push(format!(
                "src/backend_metal.rs:{no}: the texture plan SAFETY must not mention `contents()`"
            ));
        }
        for phrase in TEXTURE_PLAN_SAFETY_RATIONALE {
            if !flat.contains(phrase) {
                misses.push(format!(
                    "src/backend_metal.rs:{no}: missing `{phrase}` in the texture plan SAFETY comment"
                ));
            }
        }
    }
    assert!(
        misses.is_empty(),
        "the texture plan SAFETY comment lost its rationale:\n{}",
        misses.join("\n")
    );
}

#[test]
fn backend_metal_color_attachment_safety_comment_keeps_its_rationale() {
    let comments = safety_comments();
    let color: Vec<_> = comments
        .iter()
        .filter(|(_, text)| {
            let flat = flatten(text);
            flat.contains(COLOR_ATTACHMENT_SAFETY_MARKER) && !flat.contains("標本の取り先の添字 0")
        })
        .collect();
    assert_eq!(
        color.len(),
        2,
        "expected exactly two `// SAFETY:` comments for `{COLOR_ATTACHMENT_SAFETY_MARKER}`"
    );
    let code: Vec<(usize, &str)> = code_lines().collect();
    let mut owners: Vec<String> = color
        .iter()
        .map(|(no, _)| {
            let after = code
                .iter()
                .position(|(n, _)| n > no)
                .expect("code after SAFETY");
            owner_of(&code, after)
        })
        .collect();
    owners.sort();
    assert_eq!(
        owners,
        ["fn color_attachment_zero(", "fn new_render_pipeline("],
        "{FIX_HINT}"
    );
    let mut misses = Vec::new();
    for (no, text) in &color {
        let flat = flatten(text);
        if flat.contains("contents()") {
            misses.push(format!(
                "src/backend_metal.rs:{no}: the color attachment SAFETY must not mention `contents()`"
            ));
        }
        for phrase in COLOR_ATTACHMENT_SAFETY_RATIONALE {
            if !flat.contains(phrase) {
                misses.push(format!(
                    "src/backend_metal.rs:{no}: missing `{phrase}` in the color attachment SAFETY comment"
                ));
            }
        }
    }
    assert!(
        misses.is_empty(),
        "the color attachment SAFETY comment lost its rationale:\n{}",
        misses.join("\n")
    );
}

#[test]
fn backend_metal_sample_attachment_safety_comments_keep_their_rationale() {
    let comments = safety_comments();
    let mut misses = Vec::new();
    for (marker, phrases) in SAMPLE_ATTACHMENT_SAFETY {
        let found: Vec<_> = comments
            .iter()
            .filter(|(_, text)| flatten(text).contains(marker))
            .collect();
        assert_eq!(
            found.len(),
            1,
            "expected exactly one `// SAFETY:` comment for `{marker}`"
        );
        for (no, text) in &found {
            let flat = flatten(text);
            for phrase in *phrases {
                if !flat.contains(phrase) {
                    misses.push(format!(
                        "src/backend_metal.rs:{no}: missing `{phrase}` in the `{marker}` SAFETY comment"
                    ));
                }
            }
        }
    }
    assert!(
        misses.is_empty(),
        "a sample attachment SAFETY comment lost its rationale:\n{}",
        misses.join("\n")
    );
}

#[test]
fn backend_metal_counter_sample_safety_comment_keeps_its_rationale() {
    let comments = safety_comments();
    let found: Vec<_> = comments
        .iter()
        .filter(|(_, text)| flatten(text).contains(COUNTER_SAMPLE_SAFETY_MARKER))
        .collect();
    assert_eq!(
        found.len(),
        1,
        "expected exactly one `// SAFETY:` comment for `{COUNTER_SAMPLE_SAFETY_MARKER}`"
    );
    let mut misses = Vec::new();
    for (no, text) in &found {
        let flat = flatten(text);
        if flat.contains("contents()") {
            misses.push(format!(
                "src/backend_metal.rs:{no}: the counter sample SAFETY must not mention `contents()`"
            ));
        }
        for phrase in COUNTER_SAMPLE_SAFETY_RATIONALE {
            if !flat.contains(phrase) {
                misses.push(format!(
                    "src/backend_metal.rs:{no}: missing `{phrase}` in the counter sample SAFETY comment"
                ));
            }
        }
    }
    assert!(
        misses.is_empty(),
        "the counter sample SAFETY comment lost its rationale:\n{}",
        misses.join("\n")
    );
}

/// 描画の記録の 4 語の行は、字句・持ち主・個数が表のとおりで、ほかのコードの行にその語が無い。
#[test]
fn draw_record_words_sit_only_on_the_fixed_lines_of_record_draw() {
    let code: Vec<(usize, &str)> = code_lines().collect();
    let mut problems = Vec::new();
    for (word, text, owner, count) in DRAW_RECORD_LINES {
        let found: Vec<usize> = (0..code.len())
            .filter(|i| code[*i].1.trim() == *text)
            .collect();
        if found.len() != *count {
            problems.push(format!("`{word}`: {} lines, expected {count}", found.len()));
        }
        for i in found {
            let got = owner_of(&code, i);
            if got != *owner {
                problems.push(format!("`{word}` is in `{got}`, expected `{owner}`"));
            }
        }
    }
    for (no, line) in &code {
        let lower = line.to_lowercase();
        for (word, text, _, _) in DRAW_RECORD_LINES {
            if lower.contains(&word.to_lowercase()) && line.trim() != *text {
                problems.push(format!(
                    "src/backend_metal.rs:{no}: unexpected `{}`",
                    line.trim()
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}\n{FIX_HINT}", problems.join("\n"));
}

#[test]
fn backend_metal_draw_safety_comments_state_the_validated_preconditions() {
    let comments = safety_comments();
    let mut misses = Vec::new();
    for (marker, phrases) in DRAW_SAFETY {
        let matching: Vec<_> = comments
            .iter()
            .filter(|(_, text)| flatten(text).contains(marker))
            .collect();
        if matching.len() != 1 {
            misses.push(format!(
                "expected exactly one `// SAFETY:` comment for `{marker}`, found {}",
                matching.len()
            ));
            continue;
        }
        let (no, text) = matching[0];
        let flat = flatten(text);
        if flat.contains("contents()") {
            misses.push(format!(
                "src/backend_metal.rs:{no}: the `{marker}` SAFETY must not mention `contents()`"
            ));
        }
        for phrase in *phrases {
            if !flat.contains(phrase) {
                misses.push(format!(
                    "src/backend_metal.rs:{no}: missing `{phrase}` in the `{marker}` SAFETY comment"
                ));
            }
        }
    }
    assert!(
        misses.is_empty(),
        "the draw SAFETY comments lost their preconditions:\n{}\n{FIX_HINT}",
        misses.join("\n")
    );
}

/// `draw` と `draw_ex` は、操作の名前だけを変えて同じ `record_draw` を通る（`draw` は空の定数）。
/// device に触らない。拒否の文の頭が操作の名前になることは `record_draw` の引数で決まる。
#[test]
fn draw_and_draw_ex_both_delegate_to_record_draw() {
    let body: String = code_lines()
        .flat_map(|(_, line)| line.chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    let calls = [
        "self.record_draw(\"draw\",encoder,pipeline,vertex_buffer,vertex_count,&[])",
        "self.record_draw(\"draw_ex\",encoder,pipeline,vertex_buffer,vertex_count,vertex_constants,)",
    ];
    for call in calls {
        let expected: String = call.chars().filter(|c| !c.is_whitespace()).collect();
        assert_eq!(
            body.matches(&expected).count(),
            1,
            "missing delegation `{call}`\n{FIX_HINT}"
        );
    }
}

// TASK-1814 のポインタ。
/// CPU がバッファの中身に触れる `contents()` は 3 つの関数だけにあり、どれも直前の行で shared の storage と確かめる。
#[test]
fn backend_metal_checks_the_storage_right_before_every_contents_call() {
    let code: Vec<(usize, &str)> = code_lines().collect();
    let calls: Vec<usize> = (0..code.len())
        .filter(|i| code[*i].1.contains(".contents()"))
        .collect();
    let owners: Vec<String> = calls.iter().map(|i| owner_of(&code, *i)).collect();
    // `fn native_bytes(` は単体試験の補助。
    assert_eq!(
        owners,
        [
            "fn native_bytes(",
            "fn lend_view(",
            "fn read_range(",
            "fn write_buffer_bytes("
        ],
        "{FIX_HINT}"
    );
    for i in &calls[1..] {
        assert_eq!(
            code[i - 1].1.trim(),
            "check_cpu_access(buffer)?;",
            "line {}: {FIX_HINT}",
            code[*i].0
        );
    }
}

// TASK-1814 のポインタ。
/// `GpuOnly` の新しいバッファは、0 で埋める命令の完了を確かめてから表に入れる。
#[test]
fn backend_metal_fills_a_gpu_only_buffer_before_it_enters_the_table() {
    assert_order(
        "fnissue_buffer(",
        &[
            ".newBufferWithLength_options(",
            "ifclass.is_gpu_only(){self.fill_zero_on_gpu(&buffer,length)?;}",
            "buffers.map.insert(",
        ],
    );
    assert_order(
        "fnfill_zero_on_gpu(",
        &[
            ".fillBuffer_range_value(buffer,NSRange::new(0,length),0);",
            "commands.commit();",
            "commands.waitUntilCompleted();",
            "self.observe_group(&[commands])",
            "ifstate==GroupState::Completed{returnOk(());}",
            "Err(failure(",
        ],
    );
}

// TASK-1814 のポインタ。
/// `download_blocking` は、照らし、待ちの印、待ち、ロストの照らし、判定、読み出し、印の外し、の順に進む。
#[test]
fn backend_metal_download_blocking_judges_the_waited_submissions_before_reading() {
    assert_order(
        "fnread_after_wait(",
        &[
            "usage_access_range(",
            "reads.hold_delivering([src.__backend_id()]);",
            "hold:HeldRead{",
            "wait(self,&groups);",
            "self.check_not_lost()?;",
            "judge_read(",
            "blocking_read_result(outcome,current)?;",
            "self.read_range(OP,",
            "drop(hold);",
        ],
    );
    assert!(
        SOURCE.contains("self.read_after_wait(src, src_offset, byte_len, Self::wait_groups)"),
        "{FIX_HINT}"
    );
}

/// 関数 `function` の頭から、`steps` がこの順に並ぶことを照らす（空白を除いた字句）。
fn assert_order(function: &str, steps: &[&str]) {
    let body: String = code_lines()
        .flat_map(|(_, line)| line.chars())
        .filter(|c| !c.is_whitespace())
        .collect();
    let mut at = body.find(function).expect(function);
    // 次の関数の頭を越えない。
    let end = body[at + 2..]
        .find("->Result<")
        .and_then(|sig| {
            let rest = &body[at + 2 + sig..];
            let next = [rest.find("}fn"), rest.find("}#[")];
            next.into_iter().flatten().min().map(|e| at + 2 + sig + e)
        })
        .unwrap_or(body.len());
    for step in steps {
        let found = body[at..end].find(step).unwrap_or_else(|| {
            panic!("{function}: `{step}` is missing or out of order\n{FIX_HINT}")
        });
        at += found + step.len();
    }
}
