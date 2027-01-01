//! Vulkan の背後実装が、`vkQueueSubmit` の失敗の後に資源を手放す所を 1 つに絞り、積まれていないと言えない失敗では、記録が
//! 触った資源の全部に番号を付けてから失敗を返すことを守る。
//!
//! 対象はソースの文字列なので feature・target ではゲートしない（どの組でも同じ結果になる）。

/// Vulkan の背後実装のソース。
const BACKEND: &str = include_str!("../src/backend_vulkan.rs");

/// 描画の投入のソース。
const RENDER: &str = include_str!("../src/backend_vulkan/render_submit.rs");

/// コメントの行を除いた、`impl` の中の関数 `name` の本体（`    fn` の行から次の `    }` の行まで）。1 つだけであることも確かめる。
fn method(source: &str, name: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let head = format!("    fn {name}(");
    let starts: Vec<usize> = (0..lines.len())
        .filter(|&index| lines[index].starts_with(&head))
        .collect();
    assert_eq!(starts.len(), 1, "expected exactly one fn {name}");
    let length = lines[starts[0]..]
        .iter()
        .position(|line| *line == "    }")
        .expect("the function has no closing line");
    lines[starts[0]..starts[0] + length]
        .iter()
        .map(|line| line.trim())
        .filter(|line| !line.starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `text` が 1 回だけ現れることを確かめて、その位置を返す。
fn only(body: &str, text: &str) -> usize {
    assert_eq!(body.matches(text).count(), 1, "expected one: {text}");
    body.find(text).expect("counted above")
}

/// 下位の投入は 1 か所で呼び、その後に資源を手放すのは、結果を見る `after_queue_submit` に渡す 1 つだけ。
#[test]
fn nothing_is_released_after_the_queue_submit_without_checking_its_result() {
    assert_eq!(BACKEND.matches(".queue_submit(").count(), 1);
    assert_eq!(RENDER.matches(".queue_submit(").count(), 0);
    let body = method(BACKEND, "submit_recorded");
    let after = &body[only(&body, "device.queue_submit(")..];
    let settled = only(after, "after_queue_submit(");
    assert!(settled < only(after, "release_submitted("));
    only(
        after,
        "|submitted| release_submitted(device, pool, submitted),",
    );
    only(after, "|submitted, error| submitted.refused = Some(error),");
    for early in ["return ", "?;", "destroy_", "free_"] {
        assert_eq!(after.matches(early).count(), 0, "unexpected: {early}");
    }
}

/// 番号を払い出した後は、途中で抜けずに資源の全部へ番号を付け、最後に `confirm_queued` を通す。
#[test]
fn a_refused_submission_is_confirmed_after_every_mark() {
    let confirm = ".confirm_queued(sequence, |submitted| submitted.refused.take())";
    let cases = [
        (
            method(BACKEND, "issue_recorded"),
            "self.submit_recorded(",
            vec![
                "mark_buffers(",
                "copies.commit(buffers, sequence, state);",
                "buffers.resolves.register_resolve(id, sequence);",
                "table.mark_submitted(&taken, sequence);",
            ],
        ),
        (
            method(RENDER, "issue_render"),
            "self.submit_recorded(",
            vec![
                "mark_buffers(",
                ".mark_submitted(record.color.id, sequence, unfinished);",
                "buffers.targets.mark_written(record.color.id, sequence);",
                ".mark_submitted(target.id, sequence, unfinished);",
                "objects.mark_submitted(draw.vertex_buffer.buffer_id, sequence);",
            ],
        ),
    ];
    for (body, submit, marks) in cases {
        let issued = only(&body, submit);
        let confirmed = only(&body, confirm);
        for mark in marks {
            let at = only(&body, mark);
            assert!(issued < at && at < confirmed, "out of order: {mark}");
        }
        let between = &body[issued..confirmed];
        assert_eq!(between.matches("return ").count(), 0);
        // 投入そのものの `?` だけ。
        assert_eq!(between.matches('?').count(), 1);
    }
    let recorded = method(BACKEND, "issue_recorded");
    assert!(
        only(&recorded, confirm) < only(&recorded, "buffers.queries.require_reset(&first_used);")
    );
}
