//! 集約の結果を 1 行の JSON にする純粋関数の置き場。
//!
//! 浮動小数を使わない。出すのは識別子・件数・分数の分子と分母だけで、文字列は必ずエスケープする。
//!
//! spec との対応: `docs/spec/05-tasks.md` の TASK-1083（ポインタのみ）。

use crate::aggregate::{Aggregate, ReportKind, Success};
use crate::false_positive::FALSE_POSITIVE_THRESHOLD;
use crate::rate::{Bounds, Fraction, RateLabel};
use crate::route::{AllRoutes, Route};

/// 文字列を JSON の文字列リテラル（引用符付き）にする。
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn fraction(f: Fraction) -> String {
    format!(
        "{{\"numerator\":{},\"denominator\":{}}}",
        f.numerator, f.denominator
    )
}

fn bounds_fields(b: &Option<Bounds>) -> String {
    match b {
        Some(b) => format!(
            "\"lower\":{},\"upper\":{}",
            fraction(b.lower),
            fraction(b.upper)
        ),
        None => "\"lower\":null,\"upper\":null".to_string(),
    }
}

fn label_fields(l: RateLabel) -> String {
    match l {
        RateLabel::Ok => "\"label\":\"ok\",\"reason\":null".to_string(),
        RateLabel::Ng => "\"label\":\"ng\",\"reason\":null".to_string(),
        RateLabel::Indeterminate { reason } => {
            format!("\"label\":\"indeterminate\",\"reason\":{}", quote(reason))
        }
    }
}

fn route_name(r: Route) -> &'static str {
    match r {
        Route::Metal => "metal",
        Route::Vulkan => "vulkan",
        Route::Cuda => "cuda",
    }
}

/// 集約の結果を改行を含まない 1 行の JSON にする。
///
/// キーの順は `success`・`report`・`all_routes`・`routes`・`cells`・`false_positive`。
/// 下限・上限が無いときと理由が無いときは `null`。
pub fn render_json(a: &Aggregate) -> String {
    let success = match a.success {
        Success::Ok => "ok",
        Success::Ng => "ng",
        Success::Unresolved => "unresolved",
    };
    let report = match a.report {
        ReportKind::None => "none",
        ReportKind::PartialShortfall => "partial-shortfall",
        ReportKind::AllRoutesShortfall => "all-routes-shortfall",
        ReportKind::ReadingUndetermined => "reading-undetermined",
    };
    let all = match a.all_routes {
        AllRoutes::Hits => "hits",
        AllRoutes::DoesNotHit => "does-not-hit",
        AllRoutes::Indeterminate => "indeterminate",
    };
    let routes: Vec<String> = a
        .routes
        .iter()
        .map(|r| {
            format!(
                "{{\"route\":\"{}\",\"detected\":{},\"missed\":{},\"indeterminate\":{},{},{}}}",
                route_name(r.route),
                r.detected,
                r.missed,
                r.indeterminate,
                bounds_fields(&r.bounds),
                label_fields(r.label)
            )
        })
        .collect();
    let cells: Vec<String> = a
        .cells
        .iter()
        .map(|e| {
            format!(
                "{{\"route\":\"{}\",\"class\":{},\"detected\":{},\"missed\":{},\"indeterminate\":{},{}}}",
                route_name(e.route),
                quote(&e.class),
                e.result.detected,
                e.result.missed,
                e.result.indeterminate,
                label_fields(e.result.label)
            )
        })
        .collect();
    let fp = &a.false_positive;
    let not_run: Vec<String> = fp
        .not_run
        .iter()
        .map(|(reason, n)| format!("{{\"reason\":{},\"count\":{}}}", quote(reason), n))
        .collect();
    format!(
        "{{\"success\":\"{}\",\"report\":\"{}\",\"all_routes\":\"{}\",\"routes\":[{}],\"cells\":[{}],\"false_positive\":{{\"false_positive\":{},\"negative\":{},\"indeterminate\":{},\"not_run\":[{}],{},\"threshold\":{},{}}}}}",
        success,
        report,
        all,
        routes.join(","),
        cells.join(","),
        fp.false_positive,
        fp.negative,
        fp.indeterminate,
        not_run.join(","),
        bounds_fields(&fp.bounds),
        fraction(FALSE_POSITIVE_THRESHOLD),
        label_fields(fp.label)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aggregate::{CellEntry, aggregate};
    use crate::false_positive::{FalsePositiveResult, judge_false_positive};
    use crate::harmless::HarmlessClass;
    use crate::rate::{CellResult, REASON_FEWER_THAN_MIN};

    fn cr(d: u64, m: u64, u: u64, label: RateLabel) -> CellResult {
        CellResult {
            detected: d,
            missed: m,
            indeterminate: u,
            type_rejected: 0,
            equivalent: 0,
            not_run: Vec::new(),
            bounds: None,
            label,
        }
    }

    fn ent(route: Route, class: &str, r: CellResult) -> CellEntry {
        CellEntry {
            route,
            class: class.to_string(),
            result: r,
        }
    }

    fn fp_clean() -> FalsePositiveResult {
        judge_false_positive(&vec![HarmlessClass::Negative; 20]).unwrap()
    }

    fn render(cells: Vec<CellEntry>, fp: FalsePositiveResult) -> String {
        render_json(&aggregate(cells, fp).unwrap())
    }

    fn ok_cells() -> Vec<CellEntry> {
        Route::ALL
            .iter()
            .map(|&r| ent(r, "c1", cr(10, 0, 0, RateLabel::Ok)))
            .collect()
    }

    fn ng_cells() -> Vec<CellEntry> {
        Route::ALL
            .iter()
            .map(|&r| ent(r, "c1", cr(0, 10, 0, RateLabel::Ng)))
            .collect()
    }

    #[test]
    fn full_output_and_key_order() {
        let cells = vec![ent(Route::Metal, "c1", cr(10, 0, 0, RateLabel::Ok))];
        let s = render(cells, fp_clean());
        let want = concat!(
            "{\"success\":\"unresolved\",\"report\":\"none\",\"all_routes\":\"does-not-hit\",",
            "\"routes\":[",
            "{\"route\":\"metal\",\"detected\":10,\"missed\":0,\"indeterminate\":0,",
            "\"lower\":{\"numerator\":10,\"denominator\":10},\"upper\":{\"numerator\":10,\"denominator\":10},",
            "\"label\":\"ok\",\"reason\":null},",
            "{\"route\":\"vulkan\",\"detected\":0,\"missed\":0,\"indeterminate\":0,",
            "\"lower\":null,\"upper\":null,\"label\":\"indeterminate\",\"reason\":\"no mutants in the denominator\"},",
            "{\"route\":\"cuda\",\"detected\":0,\"missed\":0,\"indeterminate\":0,",
            "\"lower\":null,\"upper\":null,\"label\":\"indeterminate\",\"reason\":\"no mutants in the denominator\"}],",
            "\"cells\":[{\"route\":\"metal\",\"class\":\"c1\",\"detected\":10,\"missed\":0,\"indeterminate\":0,",
            "\"label\":\"ok\",\"reason\":null}],",
            "\"false_positive\":{\"false_positive\":0,\"negative\":20,\"indeterminate\":0,\"not_run\":[],",
            "\"lower\":{\"numerator\":0,\"denominator\":20},\"upper\":{\"numerator\":0,\"denominator\":20},",
            "\"threshold\":{\"numerator\":1,\"denominator\":20},\"label\":\"ok\",\"reason\":null}}"
        );
        assert_eq!(s, want);
    }

    #[test]
    fn success_report_and_all_routes_values() {
        let s = render(ok_cells(), fp_clean());
        assert!(s.starts_with(
            "{\"success\":\"ok\",\"report\":\"none\",\"all_routes\":\"does-not-hit\""
        ));
        let s = render(ng_cells(), fp_clean());
        assert!(s.starts_with(
            "{\"success\":\"ng\",\"report\":\"all-routes-shortfall\",\"all_routes\":\"hits\""
        ));
        let mut cells = ok_cells();
        cells.push(ent(Route::Metal, "c2", cr(0, 10, 0, RateLabel::Ng)));
        let s = render(cells, fp_clean());
        assert!(s.starts_with("{\"success\":\"ng\",\"report\":\"partial-shortfall\""));
        let cells = vec![
            ent(Route::Metal, "c1", cr(0, 10, 0, RateLabel::Ng)),
            ent(Route::Vulkan, "c1", cr(0, 10, 0, RateLabel::Ng)),
        ];
        let s = render(cells, fp_clean());
        assert!(s.starts_with(
            "{\"success\":\"ng\",\"report\":\"reading-undetermined\",\"all_routes\":\"indeterminate\""
        ));
    }

    #[test]
    fn indeterminate_reason_is_string() {
        let label = RateLabel::Indeterminate {
            reason: REASON_FEWER_THAN_MIN,
        };
        let s = render(vec![ent(Route::Cuda, "c1", cr(5, 0, 0, label))], fp_clean());
        assert!(s.contains(
            "\"label\":\"indeterminate\",\"reason\":\"fewer than 10 mutants in the denominator\"}]"
        ));
    }

    #[test]
    fn false_positive_null_bounds_and_not_run() {
        let nr = |r: &str| HarmlessClass::NotRun {
            reason: r.to_string(),
        };
        let fp = judge_false_positive(&[nr("b"), nr("a"), nr("b")]).unwrap();
        let s = render(ok_cells(), fp);
        assert!(s.contains(
            "\"not_run\":[{\"reason\":\"a\",\"count\":1},{\"reason\":\"b\",\"count\":2}],\"lower\":null,\"upper\":null,"
        ));
        assert!(s.contains(
            "\"threshold\":{\"numerator\":1,\"denominator\":20},\"label\":\"indeterminate\",\"reason\":\"no mutants in the denominator\"}}"
        ));
    }

    #[test]
    fn strings_are_escaped() {
        let classes = vec![HarmlessClass::NotRun {
            reason: "q\"b\\n\nr\u{1}".to_string(),
        }];
        let fp = judge_false_positive(&classes).unwrap();
        let cells = vec![ent(
            Route::Metal,
            "a\"\\\n\t\r\u{1}z",
            cr(10, 0, 0, RateLabel::Ok),
        )];
        let s = render(cells, fp);
        assert!(s.contains("\"class\":\"a\\\"\\\\\\n\\t\\r\\u0001z\""));
        assert!(s.contains("\"reason\":\"q\\\"b\\\\n\\nr\\u0001\""));
    }

    fn strip_strings(s: &str) -> String {
        let mut out = String::new();
        let mut in_str = false;
        let mut esc = false;
        for c in s.chars() {
            if in_str {
                if esc {
                    esc = false;
                } else if c == '\\' {
                    esc = true;
                } else if c == '"' {
                    in_str = false;
                }
            } else if c == '"' {
                in_str = true;
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn single_line_and_integers_only() {
        let s = render(ok_cells(), fp_clean());
        assert!(!s.contains('\n'));
        let outside = strip_strings(&s);
        assert!(!outside.contains('.'));
        assert!(!outside.contains('e') && !outside.contains('E'));
    }
}
