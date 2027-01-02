//! Metal のシェーダーのログの、キュー・コンパイル・配達・破棄のつなぎを、ソースの字句で照らす（TASK-1567 のポインタ）。
//! device は開かないので、どの OS でも流れる。

const SOURCE: &str = include_str!("../src/backend_metal.rs");
const LOG: &str = include_str!("../src/backend_metal/imp/shader_log.rs");

/// 空白と改行を除いた文字列。
fn squeeze(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// `src` の中で `head` から始まる、最初の波かっこの対の中身を、空白を除いて返す。
fn body(src: &str, head: &str) -> String {
    let start = src.find(head).unwrap_or_else(|| panic!("no {head}"));
    let open = start + src[start..].find('{').expect("open brace");
    let mut depth = 0;
    for (i, c) in src[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return squeeze(&src[open + 1..open + i]);
        }
    }
    panic!("no closing brace for {head}");
}

/// `steps` が、この順に 1 回ずつ現れる。
fn assert_order(body: &str, steps: &[&str]) {
    let positions: Vec<usize> = steps
        .iter()
        .map(|step| {
            assert_eq!(body.matches(step).count(), 1, "{step}");
            body.find(step).expect("counted above")
        })
        .collect();
    assert!(positions.is_sorted(), "{steps:?}: {positions:?}");
}

// ERR-71
#[test]
fn a_refused_request_makes_no_queue_and_a_logging_device_uses_the_logging_queue() {
    assert_order(
        &body(SOURCE, "fn request_build("),
        &[
            "log_buffer_of(&logs,shared)?",
            "check_shader_log_support(snapshot.as_ref())?",
            "ShaderLog::new(&device,bytes)?",
            "new_queue(&device,shader_log.as_ref())",
            "created.shader_log=shader_log;",
        ],
    );
    let queue = body(LOG, "fn new_queue(");
    assert!(queue.starts_with("letSome(log)=logelse{returndevice.newCommandQueue();};"));
    assert!(queue.contains("descriptor.setLogState(Some(&log.state));"));
    // device を作った後に足すキューも、同じ関数で作る。
    assert!(!squeeze(SOURCE).contains("self.device.newCommandQueue()"));
}

// ERR-71
#[test]
fn both_compile_paths_and_the_cache_key_follow_the_device() {
    let plan = "CompilePlan{logging:self.shader_log.is_some(),..compile_plan(";
    for head in ["fn compile_function_of(", "fn compile_diagnostics("] {
        assert_eq!(body(SOURCE, head).matches(plan).count(), 1, "{head}");
    }
    let key = body(SOURCE, "fn pipeline_cache_key(");
    assert!(key.contains("matchself.shader_log{Some(_)=>logging_cache_key(key),None=>key,}"));
}

/// 利用者の関数を呼ぶのは、投入の表の処理が終わった後と、破棄で待ち終えた後だけ。
// ERR-71
#[test]
fn logs_are_delivered_after_the_other_callbacks() {
    let deliver = "log.router().deliver_pending();";
    assert_order(
        &body(SOURCE, "fn drive_callbacks("),
        &["self.then_drive_reads(", deliver],
    );
    assert_eq!(squeeze(SOURCE).matches(deliver).count(), 2);
    let drop = body(SOURCE, "impl Drop for MetalDevice ");
    assert_order(
        &drop,
        &[
            "finish_all(",
            "self.keep_lent_memory();",
            "ifletSome(log)=&self.shader_log",
            deliver,
        ],
    );
}

/// 欄は宣言の順に落ちる。ログの受け取りは、キューとコマンドバッファを持つ欄より後に落ちる。
// ERR-71
#[test]
fn the_log_state_is_the_last_field_to_drop() {
    let fields = body(SOURCE, "struct MetalDevice ");
    assert!(fields.contains("queue:Retained<"));
    assert!(fields.contains("submissions:Mutex<"));
    assert!(fields.ends_with("shader_log:Option<ShaderLog>,"));
}

/// Metal が呼ぶ関数は、枠の番号と世代だけを持ち、診断の口を渡す関数を呼ばず、panic を止める。
// ERR-71
#[test]
fn the_registered_function_holds_only_the_sink_key() {
    let src = squeeze(LOG);
    assert!(src.contains("RcBlock::new(move|_:Tag,_:Tag,level:MTLLogLevel,body:Body|{"));
    assert!(src.contains("receive(sink,level,unsafe{body.as_ref()});});"));
    assert_eq!(src.matches("RcBlock::new(").count(), 1);
    assert!(!src.contains("deliver"));
    let receive = body(LOG, "fn receive(");
    assert_order(&receive, &["catch_unwind(", "SINKS.accept(sink,"]);
}
