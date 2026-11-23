//! `probe`（probe の JSON から環境の断面を作る部品）の公開テスト（TASK-2950・Issue #8488 のポインタ）。
//!
//! 入力は `scripts/metal-session.sh probe` の出力と同じキー・値の形の合成の JSON。
//! 実物の形（キー・`power_source` の綴り・`loadavg` が数 3 つの配列・`unavailable` の空配列）に合わせてある。

use measure_perf::evidence::PowerSource;
use measure_perf::probe::{ProbeError, env_snapshot_from_probe};

/// 正常な出力を組み立てる。差し替えたい欄だけ文字列で渡す。
fn probe(
    utc: &str,
    power: &str,
    low: &str,
    therm: &str,
    load: &str,
    reference: &str,
    unavailable: &str,
) -> String {
    format!(
        concat!(
            "{{\n",
            "  \"utc\": {utc},\n",
            "  \"power_source\": {power},\n",
            "  \"low_power_mode\": {low},\n",
            "  \"thermal_warning\": {therm},\n",
            "  \"loadavg\": {load},\n",
            "  \"reference\": {reference},\n",
            "  \"unavailable\": {unavailable},\n",
            "  \"not_probed\": [\"resident_process_stopped\", \"gui_login_state\"]\n",
            "}}\n"
        ),
        utc = utc,
        power = power,
        low = low,
        therm = therm,
        load = load,
        reference = reference,
        unavailable = unavailable,
    )
}

const REF_OK: &str =
    "{\"sleep_minutes\": 0, \"display_sleep_minutes\": 10, \"disk_sleep_minutes\": 10}";

fn good() -> String {
    probe(
        "\"2026-01-02T03:04:05Z\"",
        "\"ac\"",
        "false",
        "false",
        "[0.5, 1.25, 2.0]",
        REF_OK,
        "[]",
    )
}

fn run(s: &str) -> Result<measure_perf::evidence::EnvSnapshot, ProbeError> {
    env_snapshot_from_probe(s.as_bytes())
}

#[test]
fn normal_output_fills_all_five() {
    let e = run(&good()).unwrap();
    assert_eq!(e.utc.unwrap().as_str(), "2026-01-02T03:04:05Z");
    assert_eq!(e.power_source, Some(PowerSource::Ac));
    assert_eq!(e.low_power_mode, Some(false));
    assert_eq!(e.thermal_warning, Some(false));
    assert_eq!(e.loadavg.unwrap().as_milli(), [500, 1250, 2000]);
}

#[test]
fn power_sources_and_true_flags() {
    for (s, p) in [
        ("ac", PowerSource::Ac),
        ("battery", PowerSource::Battery),
        ("ups", PowerSource::Ups),
    ] {
        let j = good().replace("\"ac\"", &format!("\"{s}\""));
        assert_eq!(run(&j).unwrap().power_source, Some(p));
    }
    let j = good()
        .replace("\"low_power_mode\": false", "\"low_power_mode\": true")
        .replace("\"thermal_warning\": false", "\"thermal_warning\": true");
    let e = run(&j).unwrap();
    assert_eq!(e.low_power_mode, Some(true));
    assert_eq!(e.thermal_warning, Some(true));
}

#[test]
fn loadavg_keeps_lexemes() {
    // f64 を経由すると 0.1 + 0.2 のような値の字句は保てない。字句のまま千分の一単位になる。
    let j = good().replace("[0.5, 1.25, 2.0]", "[0.001, 12.340, 100]");
    assert_eq!(
        run(&j).unwrap().loadavg.unwrap().as_milli(),
        [1, 12340, 100_000]
    );
    // 小数部 4 桁・指数表記は字句のまま拒否される（丸めない）。
    for bad in ["[0.0001, 1, 1]", "[1e0, 1, 1]", "[-1, 1, 1]"] {
        let j = good().replace("[0.5, 1.25, 2.0]", bad);
        assert_eq!(run(&j), Err(ProbeError::InvalidValue), "{bad}");
    }
}

#[test]
fn all_zero_loadavg_as_json_dumps_writes_it_passes() {
    // Python の `json.dumps` は全 0 を `0.0` と書く。字句のまま通り、千分の一単位で 0 になる。
    let j = good().replace("[0.5, 1.25, 2.0]", "[0.0, 0.0, 0.0]");
    assert_eq!(run(&j).unwrap().loadavg.unwrap().as_milli(), [0, 0, 0]);
}

#[test]
fn boundary_loadavg_as_probe_writes_it_passes() {
    let j = good().replace("[0.5, 1.25, 2.0]", "[999999.999, 0.0, 1.0]");
    assert_eq!(
        run(&j).unwrap().loadavg.unwrap().as_milli(),
        [999_999_999, 0, 1000]
    );
}

#[test]
fn missing_keys_fail() {
    for key in [
        "utc",
        "power_source",
        "low_power_mode",
        "thermal_warning",
        "loadavg",
    ] {
        let j = good().replace(&format!("\"{key}\""), "\"other\"");
        assert_eq!(run(&j), Err(ProbeError::Missing), "{key}");
    }
}

#[test]
fn null_values_fail() {
    let cases = [
        probe("null", "\"ac\"", "false", "false", "[1,1,1]", REF_OK, "[]"),
        probe(
            "\"2026-01-02T03:04:05Z\"",
            "null",
            "false",
            "false",
            "[1,1,1]",
            REF_OK,
            "[]",
        ),
        probe(
            "\"2026-01-02T03:04:05Z\"",
            "\"ac\"",
            "null",
            "false",
            "[1,1,1]",
            REF_OK,
            "[]",
        ),
        probe(
            "\"2026-01-02T03:04:05Z\"",
            "\"ac\"",
            "false",
            "null",
            "[1,1,1]",
            REF_OK,
            "[]",
        ),
        probe(
            "\"2026-01-02T03:04:05Z\"",
            "\"ac\"",
            "false",
            "false",
            "null",
            REF_OK,
            "[]",
        ),
    ];
    for c in cases {
        assert_eq!(run(&c), Err(ProbeError::Missing));
    }
}

#[test]
fn wrong_types_fail() {
    let t = "\"2026-01-02T03:04:05Z\"";
    let cases = [
        probe("5", "\"ac\"", "false", "false", "[1,1,1]", REF_OK, "[]"),
        probe(t, "1", "false", "false", "[1,1,1]", REF_OK, "[]"),
        probe(t, "\"ac\"", "\"false\"", "false", "[1,1,1]", REF_OK, "[]"),
        probe(t, "\"ac\"", "false", "0", "[1,1,1]", REF_OK, "[]"),
        probe(t, "\"ac\"", "false", "false", "\"1 1 1\"", REF_OK, "[]"),
        probe(t, "\"ac\"", "false", "false", "[1, \"1\", 1]", REF_OK, "[]"),
        probe(t, "\"ac\"", "false", "false", "[1, null, 1]", REF_OK, "[]"),
    ];
    for c in cases {
        assert_eq!(run(&c), Err(ProbeError::WrongType), "{c}");
    }
    assert_eq!(run("[]"), Err(ProbeError::WrongType));
}

#[test]
fn malformed_values_fail() {
    let t = "\"2026-01-02T03:04:05Z\"";
    let cases = [
        probe(
            "\"2026-13-02T03:04:05Z\"",
            "\"ac\"",
            "false",
            "false",
            "[1,1,1]",
            REF_OK,
            "[]",
        ),
        probe(
            "\"2026-01-02 03:04:05\"",
            "\"ac\"",
            "false",
            "false",
            "[1,1,1]",
            REF_OK,
            "[]",
        ),
        probe(t, "\"AC\"", "false", "false", "[1,1,1]", REF_OK, "[]"),
        probe(t, "\"solar\"", "false", "false", "[1,1,1]", REF_OK, "[]"),
        probe(t, "\"ac\"", "false", "false", "[1,1]", REF_OK, "[]"),
        probe(t, "\"ac\"", "false", "false", "[1,1,1,1]", REF_OK, "[]"),
        probe(t, "\"ac\"", "false", "false", "[]", REF_OK, "[]"),
    ];
    for c in cases {
        assert_eq!(run(&c), Err(ProbeError::InvalidValue), "{c}");
    }
}

#[test]
fn unavailable_must_be_an_empty_array() {
    let t = "\"2026-01-02T03:04:05Z\"";
    // reference だけが取れず、5 つの値は有効（probe は終了コード 1 で出す）。
    let ref_null =
        "{\"sleep_minutes\": null, \"display_sleep_minutes\": null, \"disk_sleep_minutes\": null}";
    let j = probe(
        t,
        "\"ac\"",
        "false",
        "false",
        "[0.5, 1.25, 2.0]",
        ref_null,
        "[\"reference.sleep_minutes\", \"reference.display_sleep_minutes\", \"reference.disk_sleep_minutes\"]",
    );
    assert_eq!(run(&j), Err(ProbeError::Unavailable));
    for u in ["[\"utc\"]", "null", "{}", "\"\"", "0"] {
        let j = probe(t, "\"ac\"", "false", "false", "[1,1,1]", REF_OK, u);
        assert_eq!(run(&j), Err(ProbeError::Unavailable), "{u}");
    }
    let j = good().replace("\"unavailable\"", "\"other\"");
    assert_eq!(run(&j), Err(ProbeError::Unavailable));
}

#[test]
fn reference_and_not_probed_are_not_read() {
    // reference が欠けても、not_probed が欠けても、unavailable が空なら通る。
    let j = concat!(
        "{\"utc\": \"2026-01-02T03:04:05Z\", \"power_source\": \"ups\", ",
        "\"low_power_mode\": true, \"thermal_warning\": false, ",
        "\"loadavg\": [1, 2, 3], \"unavailable\": []}"
    );
    assert!(run(j).is_ok());
}

#[test]
fn invalid_json_fails() {
    for s in [
        "",
        "{",
        "{\"utc\": 1} x",
        "{\"a\": 1, \"a\": 2}",
        "\u{3042}",
    ] {
        assert_eq!(run(s), Err(ProbeError::Json), "{s:?}");
    }
}

#[test]
fn errors_do_not_echo_values() {
    let j = good().replace("\"ac\"", "\"secret-power-value\"");
    let e = run(&j).unwrap_err();
    assert!(!e.to_string().contains("secret"));
    assert!(!format!("{e:?}").contains("secret"));
}
