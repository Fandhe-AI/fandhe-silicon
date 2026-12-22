//! 呼び出しの記録の始まりと書き出しを、実際のファイルで確かめる（TASK-1422 のポインタ）。

use fandhe_silicon_core::device_descriptor::Trace;
use fandhe_silicon_core::device_trace::{__backend_begin_trace, TraceRecording};
use fandhe_silicon_core::error::ContractError;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// 試験ごとの空のディレクトリ。落とすと消す。
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "device-trace-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir).expect("create a scratch directory");
        Self(dir)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(&self.0)
            .expect("read the scratch directory")
            .map(|e| e.expect("entry").file_name().into_string().expect("utf-8"))
            .collect();
        names.sort_unstable();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn begin(dir: &Path) -> Result<Option<TraceRecording>, ContractError> {
    __backend_begin_trace(&Trace::Directory(dir.to_path_buf()))
}

fn read(path: PathBuf) -> String {
    std::fs::read_to_string(path).expect("read the recording")
}

#[test]
fn off_begins_nothing() {
    assert!(matches!(__backend_begin_trace(&Trace::Off), Ok(None)));
}

#[test]
fn a_recording_has_the_header_and_one_line_per_operation() {
    let scratch = Scratch::new();
    let recording = begin(&scratch.0).expect("begin").expect("a recording");
    let path = scratch.0.join("fandhe-silicon-trace-1.txt");
    assert_eq!(read(path.clone()), "fandhe-silicon-trace 1\n");

    recording.__backend_record("allocate", Ok(()), &[("bytes", 16), ("id", 1)]);
    let error = ContractError::InvalidArgument("detail".to_string());
    recording.__backend_record("upload", Err(&error), &[("dst", 1), ("offset", 8)]);
    assert_eq!(recording.write_error(), None);
    assert_eq!(
        read(path),
        "fandhe-silicon-trace 1\nallocate ok bytes=16 id=1\nupload InvalidArgument dst=1 offset=8\n"
    );
    assert_eq!(format!("{recording:?}"), "TraceRecording(..)");
}

#[test]
fn an_existing_file_is_kept_and_the_next_number_is_used() {
    let scratch = Scratch::new();
    let taken = scratch.0.join("fandhe-silicon-trace-1.txt");
    std::fs::write(&taken, "keep").expect("write");
    let first = begin(&scratch.0).expect("begin");
    let second = begin(&scratch.0).expect("begin");
    assert!(first.is_some() && second.is_some());
    assert_eq!(read(taken), "keep");
    assert_eq!(
        scratch.names(),
        [
            "fandhe-silicon-trace-1.txt",
            "fandhe-silicon-trace-2.txt",
            "fandhe-silicon-trace-3.txt"
        ]
    );
}

#[test]
fn a_missing_directory_a_file_and_an_empty_path_are_refused_without_a_path() {
    let scratch = Scratch::new();
    let missing = scratch.0.join("missing");
    let file = scratch.0.join("file");
    std::fs::write(&file, "x").expect("write");
    for dir in [missing.clone(), file, PathBuf::new()] {
        match begin(&dir) {
            Err(ContractError::DeviceUnavailable(s)) => {
                assert!(!s.contains("device-trace-"), "{s}");
                assert!(s.starts_with("trace "), "{s}");
            }
            other => panic!("expected DeviceUnavailable, got {other:?}"),
        }
    }
    assert!(!missing.exists());
    assert_eq!(scratch.names(), ["file"]);
}

#[test]
fn nothing_is_created_when_the_numbers_run_out() {
    let scratch = Scratch::new();
    for n in 1..=9_999 {
        let path = scratch.0.join(format!("fandhe-silicon-trace-{n}.txt"));
        std::fs::File::create(path).expect("create");
    }
    match begin(&scratch.0) {
        Err(ContractError::DeviceUnavailable(s)) => {
            assert!(!s.contains("device-trace-"), "{s}");
            assert!(s.starts_with("trace "), "{s}");
        }
        other => panic!("expected DeviceUnavailable, got {other:?}"),
    }
    assert_eq!(scratch.names().len(), 9_999);
}

#[test]
fn lines_from_several_threads_are_not_mixed() {
    let scratch = Scratch::new();
    let recording = begin(&scratch.0).expect("begin").expect("a recording");
    std::thread::scope(|s| {
        for t in 0..4 {
            let recording = &recording;
            s.spawn(move || {
                for n in 0..50 {
                    recording.__backend_record("op", Ok(()), &[("thread", t), ("n", n)]);
                }
            });
        }
    });
    let text = read(scratch.0.join("fandhe-silicon-trace-1.txt"));
    let mut lines: Vec<_> = text.lines().skip(1).map(str::to_string).collect();
    lines.sort_unstable();
    let mut want: Vec<_> = (0..4)
        .flat_map(|t| (0..50).map(move |n| format!("op ok thread={t} n={n}")))
        .collect();
    want.sort_unstable();
    assert_eq!(lines, want);
}
