//! 時刻の分解能の純粋な関数と、CPU の時計の測定・出力の形の試験（TASK-2950 のポインタ）。device に触れない。

use measure_clock_resolution::{
    CPU_READINGS, Config, ResolutionError, adjacent_differences, args_from_os, check_time_order,
    cpu_resolution, distinct_differences, elapsed_ns, histogram, min_distinct_difference,
    min_nonzero, parse_args, read_cpu_clock, report_error, run_main, runs, seconds_span_to_ns,
    write_summary, write_summary_json,
};
use measure_perf::record::{CommitSha, Id, SessionRef, UtcTime};
use std::io::Write;
use std::time::{Duration, Instant};

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn adjacent_differences_are_the_gaps_between_readings() {
    assert_eq!(
        adjacent_differences(&[0, 0, 41, 83, 83]),
        Ok(vec![0, 41, 42, 0])
    );
    assert_eq!(adjacent_differences(&[5]), Err(ResolutionError::Empty));
    assert_eq!(adjacent_differences(&[]), Err(ResolutionError::Empty));
    assert_eq!(
        adjacent_differences(&[10, 9]),
        Err(ResolutionError::InvalidTime)
    );
}

#[test]
fn min_nonzero_skips_zero_and_rejects_all_zero() {
    assert_eq!(min_nonzero(&[0, 42, 41, 0, 83]), Ok(41));
    assert_eq!(
        min_nonzero(&[0, 0]),
        Err(ResolutionError::NoNonzeroDifference)
    );
    assert_eq!(min_nonzero(&[]), Err(ResolutionError::Empty));
}

#[test]
fn histogram_counts_each_value_in_ascending_order() {
    let mut values = [41, 0, 41, 42, 0, 0];
    assert_eq!(
        histogram(&mut values).collect::<Vec<_>>(),
        vec![(0, 3), (41, 2), (42, 1)]
    );
    assert_eq!(values, [0, 0, 0, 41, 41, 42]);
    assert_eq!(runs(&[]).next(), None);
}

#[test]
fn distinct_differences_use_sorted_distinct_values() {
    assert_eq!(
        distinct_differences(&[125, 42, 125, 0, 83]),
        Ok(vec![42, 41, 42])
    );
    assert_eq!(distinct_differences(&[7, 7, 7]), Ok(Vec::new()));
    assert_eq!(min_distinct_difference(&[125, 42, 125, 0, 83]), Ok(41));
    assert_eq!(
        min_distinct_difference(&[7, 7, 7]),
        Err(ResolutionError::NoDistinctPair)
    );
    assert_eq!(min_distinct_difference(&[]), Err(ResolutionError::Empty));
}

#[test]
fn seconds_span_rounds_half_away_from_zero() {
    assert_eq!(seconds_span_to_ns(1.0, 1.0), Ok(0));
    assert_eq!(seconds_span_to_ns(2.0, 2.0 + 0.5e-9), Ok(1));
    assert_eq!(seconds_span_to_ns(1.0, 1.000_001), Ok(1000));
    assert_eq!(seconds_span_to_ns(2.5e-9, 5e-9), Ok(3));
    assert_eq!(
        seconds_span_to_ns(0.0, 1.0),
        Err(ResolutionError::InvalidTime)
    );
    assert_eq!(
        seconds_span_to_ns(2.0, 1.0),
        Err(ResolutionError::InvalidTime)
    );
    assert_eq!(
        seconds_span_to_ns(f64::NAN, 1.0),
        Err(ResolutionError::InvalidTime)
    );
    assert_eq!(
        seconds_span_to_ns(1.0, f64::INFINITY),
        Err(ResolutionError::InvalidTime)
    );
    assert_eq!(seconds_span_to_ns(1.0, 3.0), Ok(2_000_000_000));
    assert_eq!(
        seconds_span_to_ns(1.0, 1.0e11),
        Err(ResolutionError::Overflow)
    );
}

#[test]
fn cpu_resolution_reports_min_nonzero_and_distribution() {
    let r = cpu_resolution(&[0, 0, 41, 83, 83, 125]).unwrap();
    assert_eq!(r.readings(), 6);
    assert_eq!(r.resolution_ns(), 41);
    assert_eq!(r.differences(), [0, 0, 41, 42, 42]);
    assert_eq!(
        runs(r.differences()).collect::<Vec<_>>(),
        vec![(0, 2), (41, 1), (42, 2)]
    );
    assert_eq!(
        cpu_resolution(&[3, 3, 3]),
        Err(ResolutionError::NoNonzeroDifference)
    );
}

#[test]
fn reading_the_cpu_clock_is_monotonic_and_counted() {
    let v = read_cpu_clock(1000).unwrap();
    assert_eq!(v.len(), 1000);
    assert_eq!(v[0], 0);
    assert!(v.windows(2).all(|w| w[0] <= w[1]));
    assert_eq!(read_cpu_clock(1), Err(ResolutionError::Empty));
    assert_eq!(CPU_READINGS, 1_000_000);
}

#[test]
fn parse_args_requires_a_run_id_and_rejects_unknown_or_duplicate() {
    let c = parse_args(&args(&["--run-id", "r1", "--session-ref", "s-1"])).unwrap();
    assert_eq!(c.run_id.as_str(), "r1");
    assert_eq!(c.session_ref.as_str(), "s-1");
    assert_eq!(c.repo_commit, None);
    assert_eq!(
        parse_args(&args(&[])),
        Err(ResolutionError::Usage("--run-id is required"))
    );
    assert_eq!(
        parse_args(&args(&["--x", "1"])),
        Err(ResolutionError::Usage("unknown argument"))
    );
    assert_eq!(
        parse_args(&args(&["--run-id", "a", "--run-id", "b"])),
        Err(ResolutionError::Usage("duplicate argument"))
    );
    assert_eq!(
        parse_args(&args(&["--run-id"])),
        Err(ResolutionError::Usage("missing value"))
    );
    assert_eq!(
        parse_args(&args(&["--run-id", "A!"])),
        Err(ResolutionError::Usage("invalid value"))
    );
}

#[test]
fn summary_json_has_fixed_fields_and_order() {
    let config = Config {
        run_id: Id::parse("r1").unwrap(),
        session_ref: SessionRef::Session(Id::parse("s-1").unwrap()),
        repo_commit: None,
    };
    let t = UtcTime::parse("2026-11-20T00:00:00Z").unwrap();
    let r = cpu_resolution(&[0, 41, 41]).unwrap();
    let mut out = Vec::new();
    write_summary_json(&mut out, &config, &t, &t, "cpu-instant", &r).unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "{\"task_id\":\"TASK-2950\",\"run_id\":\"r1\",\"session_ref\":\"s-1\",\"started_utc\":\"2026-11-20T00:00:00Z\",\"ended_utc\":\"2026-11-20T00:00:00Z\",\"repo_commit\":null,\"clock\":\"cpu-instant\",\"readings\":3,\"resolution_ns\":41,\"differences\":[[0,1],[41,1]]}"
    );
}

/// 書いたバイトと flush の回数を数える出力。`fail_flush` なら flush を失敗にする。
#[derive(Default)]
struct Sink {
    bytes: Vec<u8>,
    flushes: usize,
    fail_flush: bool,
}

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.flushes += 1;
        if self.fail_flush {
            return Err(std::io::Error::other("flush"));
        }
        Ok(())
    }
}

#[test]
fn write_summary_writes_one_fixed_line_and_flushes() {
    let config = parse_args(&args(&["--run-id", "r1"])).unwrap();
    let start = Duration::new(1_795_132_800, 600_000_000);
    let end = Duration::new(1_795_132_801, 200_000_000);
    let mut out = Sink::default();
    write_summary(&config, start, end, &[0, 41, 41, 83], &mut out).unwrap();
    assert_eq!(
        String::from_utf8(out.bytes).unwrap(),
        "{\"task_id\":\"TASK-2950\",\"run_id\":\"r1\",\"session_ref\":\"_none\",\"started_utc\":\"2026-11-20T00:00:00Z\",\"ended_utc\":\"2026-11-20T00:00:01Z\",\"repo_commit\":null,\"clock\":\"cpu-instant\",\"readings\":4,\"resolution_ns\":41,\"differences\":[[0,1],[41,1],[42,1]]}\n"
    );
    assert_eq!(out.flushes, 1);
}

#[test]
fn write_summary_rejects_a_wall_clock_going_back_within_a_second() {
    let config = parse_args(&args(&["--run-id", "r1"])).unwrap();
    let mut out = Sink::default();
    assert_eq!(
        write_summary(
            &config,
            Duration::new(1_795_132_800, 600_000_000),
            Duration::new(1_795_132_800, 500_000_000),
            &[0, 41],
            &mut out
        ),
        Err(ResolutionError::InvalidTime)
    );
    assert!(out.bytes.is_empty());
    let mut failing = Sink {
        fail_flush: true,
        ..Sink::default()
    };
    assert_eq!(
        write_summary(
            &config,
            Duration::new(1_795_132_800, 0),
            Duration::new(1_795_132_800, 0),
            &[0, 41],
            &mut failing
        ),
        Err(ResolutionError::Output)
    );
}

#[test]
fn wall_clock_order_is_compared_below_a_second() {
    let d = |s: u64, ms: u32| Duration::new(s, ms * 1_000_000);
    assert_eq!(check_time_order(d(10, 0), d(10, 0)), Ok(()));
    assert_eq!(check_time_order(d(10, 500), d(10, 600)), Ok(()));
    assert_eq!(
        check_time_order(d(11, 0), d(10, 0)),
        Err(ResolutionError::InvalidTime)
    );
    assert_eq!(
        check_time_order(d(10, 600), d(10, 500)),
        Err(ResolutionError::InvalidTime)
    );
}

#[test]
fn elapsed_ns_compares_each_reading_with_the_previous_one() {
    let t0 = Instant::now();
    let ns = Duration::from_nanos;
    assert_eq!(elapsed_ns(&[t0, t0, t0 + ns(41)]), Ok(vec![0, 0, 41]));
    assert_eq!(
        elapsed_ns(&[t0, t0 + ns(80), t0 + ns(60)]),
        Err(ResolutionError::InvalidTime)
    );
    assert_eq!(elapsed_ns(&[t0]), Err(ResolutionError::Empty));
}

#[test]
fn reading_an_unallocatable_count_is_an_allocation_error() {
    assert_eq!(read_cpu_clock(usize::MAX), Err(ResolutionError::Allocation));
    assert_eq!(
        ResolutionError::Allocation.to_string(),
        "cannot allocate memory"
    );
}

#[cfg(unix)]
#[test]
fn a_non_utf8_argument_is_a_usage_error_with_exit_code_2() {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    assert_eq!(
        args_from_os([std::ffi::OsString::from_vec(vec![0x66, 0xff, 0x6f])]),
        Err(ResolutionError::Usage("invalid value"))
    );
    assert_eq!(
        args_from_os(["--run-id".into(), "r1".into()]),
        Ok(args(&["--run-id", "r1"]))
    );
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_clock-resolution"))
        .arg(std::ffi::OsStr::from_bytes(&[0x66, 0xff, 0x6f]))
        .output()
        .expect("spawn");
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert_eq!(out.stderr, b"error: usage: invalid value\n");
}

/// 1 万個の読みの固定の列（差は 0〜1002 ns の 16 種類）。
fn fixed_readings() -> Vec<u64> {
    let steps = [0_u64, 41, 42, 83, 41, 125, 0, 42, 1000, 41];
    let mut readings = vec![0_u64];
    for i in 1..10_000_u64 {
        let last = readings[readings.len() - 1];
        readings.push(last + steps[(i % 10) as usize] + i % 3);
    }
    readings
}

#[test]
fn the_summary_line_of_fixed_readings_is_the_fixed_text() {
    let config = Config {
        run_id: Id::parse("run-2950-a").unwrap(),
        session_ref: SessionRef::Session(Id::parse("s-20261120-01").unwrap()),
        repo_commit: Some(CommitSha::parse("0123456789abcdef0123456789abcdef01234567").unwrap()),
    };
    let start = Duration::new(1_795_132_800, 600_000_000);
    let end = Duration::new(1_795_132_861, 250_000_000);
    let mut out = Sink::default();
    write_summary(&config, start, end, &fixed_readings(), &mut out).unwrap();
    assert_eq!(
        String::from_utf8(out.bytes).unwrap(),
        r#"{"task_id":"TASK-2950","run_id":"run-2950-a","session_ref":"s-20261120-01","started_utc":"2026-11-20T00:00:00Z","ended_utc":"2026-11-20T00:01:01Z","repo_commit":"0123456789abcdef0123456789abcdef01234567","clock":"cpu-instant","readings":10000,"resolution_ns":1,"differences":[[0,667],[1,666],[2,666],[41,1000],[42,1667],[43,1666],[44,667],[83,334],[84,333],[85,333],[125,333],[126,333],[127,334],[1000,333],[1001,333],[1002,334]]}"#.to_owned() + "\n"
    );
}

/// 長さだけを大きく名乗る、空の引数の列。
struct HugeArgs;

impl Iterator for HugeArgs {
    type Item = std::ffi::OsString;
    fn next(&mut self) -> Option<Self::Item> {
        None
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (usize::MAX, Some(usize::MAX))
    }
}

impl ExactSizeIterator for HugeArgs {}

#[test]
fn an_unallocatable_argument_count_is_an_allocation_error() {
    assert_eq!(args_from_os(HugeArgs), Err(ResolutionError::Allocation));
}

/// 実際の要素数より短い長さを名乗る引数の列（`len()` は 1 を返すが 3 つ返す）。
struct ShortLen(std::vec::IntoIter<std::ffi::OsString>);

impl Iterator for ShortLen {
    type Item = std::ffi::OsString;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next()
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (1, Some(1))
    }
}

impl ExactSizeIterator for ShortLen {}

#[test]
fn an_argument_list_longer_than_its_declared_length_is_returned_whole() {
    let list = ShortLen(vec!["--run-id".into(), "r1".into(), "x".into()].into_iter());
    assert_eq!(args_from_os(list), Ok(args(&["--run-id", "r1", "x"])));
}

/// 書き込みも flush も失敗する出力。
struct Broken;

impl Write for Broken {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("write"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Err(std::io::Error::other("flush"))
    }
}

#[test]
fn write_summary_maps_a_failing_output_to_the_output_error() {
    let config = parse_args(&args(&["--run-id", "r1"])).unwrap();
    let start = Duration::new(1_795_132_800, 0);
    let end = Duration::new(1_795_132_801, 0);
    assert_eq!(
        write_summary(&config, start, end, &[0, 41, 83], &mut Broken),
        Err(ResolutionError::Output)
    );
}

#[test]
fn write_summary_maps_a_failing_flush_to_the_output_error() {
    let config = parse_args(&args(&["--run-id", "r1"])).unwrap();
    let start = Duration::new(1_795_132_800, 0);
    let end = Duration::new(1_795_132_801, 0);
    let mut out = Sink {
        fail_flush: true,
        ..Sink::default()
    };
    assert_eq!(
        write_summary(&config, start, end, &[0, 41, 83], &mut out),
        Err(ResolutionError::Output)
    );
    assert_eq!(out.bytes.iter().filter(|b| **b == b'\n').count(), 1);
}

#[test]
fn usage_errors_exit_with_2_and_other_failures_with_1() {
    assert_eq!(ResolutionError::Usage("unknown argument").exit_code(), 2);
    for e in [
        ResolutionError::Empty,
        ResolutionError::NoNonzeroDifference,
        ResolutionError::NoDistinctPair,
        ResolutionError::InvalidTime,
        ResolutionError::Overflow,
        ResolutionError::Clock,
        ResolutionError::Output,
        ResolutionError::Allocation,
    ] {
        assert_eq!(e.exit_code(), 1);
    }
}

#[test]
fn run_main_returns_the_exit_code_of_each_failure_and_writes_one_line() {
    let mut out = Sink::default();
    let mut err = Sink::default();
    assert_eq!(
        run_main(["--bogus".into(), "x".into()], &mut out, &mut err),
        2
    );
    assert_eq!(out.bytes, b"");
    assert_eq!(
        String::from_utf8(err.bytes).unwrap(),
        "error: usage: unknown argument\n"
    );
    assert_eq!(err.flushes, 1);

    let mut out = Sink::default();
    let mut err = Sink::default();
    assert_eq!(run_main(HugeArgs, &mut out, &mut err), 1);
    assert_eq!(out.bytes, b"");
    assert_eq!(
        String::from_utf8(err.bytes).unwrap(),
        "error: cannot allocate memory\n"
    );

    // 実の時計を読む bin 全体の経路。壁時計が戻ったときは `InvalidTime` の 1 になるので、どちらも許す。
    let mut out = Sink::default();
    let mut err = Sink::default();
    match run_main(["--run-id".into(), "r1".into()], &mut out, &mut err) {
        0 => {
            assert_eq!(out.bytes.iter().filter(|b| **b == b'\n').count(), 1);
            assert!(
                out.bytes
                    .starts_with(b"{\"task_id\":\"TASK-2950\",\"run_id\":\"r1\",")
            );
            assert_eq!(err.bytes, b"");
        }
        1 => {
            assert_eq!(out.bytes, b"");
            assert_eq!(err.bytes, b"error: invalid time value\n");
        }
        code => panic!("unexpected exit code {code}"),
    }
}

#[test]
fn a_failure_to_write_the_diagnostic_keeps_the_exit_code() {
    assert_eq!(
        report_error(&mut Broken, &ResolutionError::Allocation, 1),
        1
    );
    assert_eq!(
        run_main(
            ["--bogus".into(), "x".into()],
            &mut Sink::default(),
            &mut Broken
        ),
        2
    );
    assert_eq!(run_main(HugeArgs, &mut Sink::default(), &mut Broken), 1);
}

#[test]
fn a_failure_to_flush_the_diagnostic_keeps_the_exit_code() {
    let failing = || Sink {
        fail_flush: true,
        ..Sink::default()
    };
    let mut err = failing();
    assert_eq!(report_error(&mut err, &ResolutionError::Allocation, 1), 1);
    assert_eq!(err.bytes, b"error: cannot allocate memory\n");
    let mut err = failing();
    assert_eq!(
        run_main(
            ["--bogus".into(), "x".into()],
            &mut Sink::default(),
            &mut err
        ),
        2
    );
    assert_eq!(err.bytes, b"error: usage: unknown argument\n");
    let mut err = failing();
    assert_eq!(run_main(HugeArgs, &mut Sink::default(), &mut err), 1);
    assert_eq!(err.bytes, b"error: cannot allocate memory\n");
}
