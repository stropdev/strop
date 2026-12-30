use super::*;

fn sh(script: &str) -> Command {
    let mut command = Command::new("sh");
    command.arg("-c").arg(script);
    command
}

fn policy(stdin: StdinPolicy, deadline: Duration) -> CapturePolicy {
    CapturePolicy {
        stdin,
        deadline,
        ..CapturePolicy::default()
    }
}

fn run_capture(
    script: &'static str,
    policy: CapturePolicy<'static>,
) -> Result<CommandOutput, CaptureError> {
    let (tx, rx) = channel();
    let _owner = crate::worker::spawn(
        "capture-oracle",
        move |outcome| {
            strop_core::shutdown::send_or_shutdown(&tx, outcome);
        },
        move |token| {
            strop_core::worker::Outcome::Success(capture_with(
                &mut sh(script),
                &token,
                &policy,
                crate::cap::mint_host_caps().clock,
            ))
        },
    );
    match rx
        .recv_timeout(Duration::from_secs(10))
        .expect("capture settled")
    {
        strop_core::worker::Outcome::Success(result) => result,
        _ => panic!("capture worker failed"),
    }
}

#[test]
fn small_outputs_come_back_whole() {
    let output = run_capture("echo out; echo err >&2", CapturePolicy::default()).unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"out\n");
    assert_eq!(output.stderr, b"err\n");
    assert_eq!(output.stdout_dropped, 0);
    assert_eq!(output.stderr_dropped, 0);
}

#[test]
fn stdout_keeps_the_head_and_counts_the_drops() {
    let bounded = CapturePolicy {
        stdout_limit: 1000,
        ..CapturePolicy::default()
    };
    let output = run_capture("yes | head -c 200000", bounded).unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout.len(), 1000);
    assert_eq!(output.stdout_dropped, 199000);
    assert!(output
        .stdout
        .iter()
        .all(|&byte| byte == b'y' || byte == b'\n'));
}

#[test]
fn stderr_tail_keeps_the_final_record() {
    let bounded = CapturePolicy {
        stderr_limit: 1000,
        stderr_tail: 64,
        ..CapturePolicy::default()
    };
    let script = "printf 'start'; head -c 100000 /dev/zero 1>&2; printf 'END-MARK' 1>&2";
    let output = run_capture(script, bounded).unwrap();
    assert!(output.status.success());
    assert_eq!(output.stderr_dropped, 98_944);
    assert_eq!(output.stderr.len(), 1064);
    assert!(output.stderr.ends_with(b"END-MARK"), "{:?}", output.stderr);
}

#[test]
fn null_stdin_delivers_eof_immediately() {
    let output = run_capture("read line; echo done", CapturePolicy::default()).unwrap();
    assert_eq!(output.stdout, b"done\n");
}

#[test]
fn held_stdin_is_open_rather_than_eof() {
    // `read` would return instantly on EOF; an open pipe with no
    // data blocks, so only the deadline can end this — proving the
    // writer was genuinely held.
    let held = policy(StdinPolicy::Held, Duration::from_secs(2));
    assert!(matches!(
        run_capture("read line; echo done", held),
        Err(CaptureError::TimedOut(_))
    ));
}

fn stream_policy(deadline: Duration) -> StreamPolicy {
    StreamPolicy {
        stderr_limit: LIMIT,
        stderr_tail: 0,
        deadline,
        hold_stdin: false,
    }
}

fn run_stream<E: Send + 'static>(
    script: &'static str,
    policy: StreamPolicy,
    consume: impl FnMut(&[u8]) -> Result<(), E> + Send + 'static,
) -> Result<(StreamOutput, Vec<u8>), StreamError<E>>
where
    StreamError<E>: Send,
{
    let (tx, rx) = channel();
    let _owner = crate::worker::spawn(
        "stream-oracle",
        move |outcome| {
            strop_core::shutdown::send_or_shutdown(&tx, outcome);
        },
        move |token| {
            let mut seen = Vec::new();
            let mut consume = consume;
            let result = stream_with(
                &mut sh(script),
                &token,
                &policy,
                crate::cap::mint_host_caps().clock,
                |chunk| {
                    seen.extend_from_slice(chunk);
                    consume(chunk)
                },
            );
            strop_core::worker::Outcome::Success(result.map(|output| (output, seen)))
        },
    );
    match rx
        .recv_timeout(Duration::from_secs(10))
        .expect("stream settled")
    {
        strop_core::worker::Outcome::Success(result) => result,
        _ => panic!("stream worker failed"),
    }
}

#[test]
fn streaming_delivers_every_byte_whole_and_unbounded() {
    // 2 MB — thirty times the old capture ceiling — flows through
    // the consumer with nothing retained by the supervisor.
    let (output, seen) = run_stream::<String>(
        "yes | head -c 2000000; echo err >&2",
        stream_policy(Duration::from_secs(10)),
        |_| Ok(()),
    )
    .unwrap();
    assert!(output.status.success());
    assert_eq!(seen.len(), 2_000_000);
    assert!(seen.iter().all(|&byte| byte == b'y' || byte == b'\n'));
    assert_eq!(output.stderr, b"err\n");
}

#[test]
fn a_consumer_error_kills_the_child_promptly() {
    // `yes` never ends on its own; only the consumer's refusal can
    // end the run, and it must do so well inside the deadline.
    let mut delivered = 0u64;
    let result = run_stream(
        "yes",
        stream_policy(Duration::from_secs(30)),
        move |chunk| {
            delivered += chunk.len() as u64;
            if delivered >= 100_000 {
                Err("enough".to_string())
            } else {
                Ok(())
            }
        },
    );
    assert!(matches!(
        result,
        Err(StreamError::Consumer(error)) if error == "enough"
    ));
}

#[test]
fn a_silent_child_still_times_out() {
    let result = run_stream::<String>(
        "sleep 30",
        stream_policy(Duration::from_secs(1)),
        |_| Ok(()),
    );
    assert!(matches!(result, Err(StreamError::TimedOut(_))));
}

/// A reader that plays back scripted results.
struct Script(std::collections::VecDeque<io::Result<Vec<u8>>>);

impl Read for Script {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.0.pop_front() {
            None => Ok(0),
            Some(Err(error)) => Err(error),
            Some(Ok(bytes)) => {
                buffer[..bytes.len()].copy_from_slice(&bytes);
                Ok(bytes.len())
            }
        }
    }
}

fn script(steps: Vec<io::Result<Vec<u8>>>) -> Script {
    Script(steps.into())
}

fn interrupted() -> io::Result<Vec<u8>> {
    Err(io::ErrorKind::Interrupted.into())
}

#[test]
fn the_default_bounds_are_64_kib_and_30_seconds() {
    assert_eq!(LIMIT, 65_536);
    assert_eq!(CHUNK, 65_536);
    assert_eq!(DEADLINE, Duration::from_secs(30));
    let policy = CapturePolicy::default();
    assert_eq!((policy.stdout_limit, policy.stderr_limit), (65_536, 65_536));
    assert_eq!((policy.stderr_tail, policy.deadline), (0, DEADLINE));
    let (token, _handle) = CancelToken::standalone();
    let output = capture(
        &mut sh("head -c 100000 /dev/zero; head -c 70000 /dev/zero >&2"),
        &token,
        crate::cap::mint_host_caps().clock,
    )
    .map_err(|failure| failure.message)
    .unwrap();
    assert_eq!(
        (output.stdout.len(), output.stdout_dropped),
        (65_536, 34_464)
    );
    assert_eq!(
        (output.stderr.len(), output.stderr_dropped),
        (65_536, 4_464)
    );
}

#[test]
fn a_pipe_keeps_the_head_then_the_tail_and_counts_between() {
    let read = |steps: Vec<io::Result<Vec<u8>>>, head, tail| {
        let kept = read_pipe(script(steps), head, tail).unwrap();
        (kept.bytes, kept.dropped)
    };
    // under the head: all kept; exactly the head: all kept
    assert_eq!(read(vec![Ok(b"abc".to_vec())], 5, 0), (b"abc".to_vec(), 0));
    assert_eq!(
        read(vec![Ok(b"abcde".to_vec())], 5, 0),
        (b"abcde".to_vec(), 0)
    );
    // beyond it with no tail: dropped, across chunks
    assert_eq!(
        read(
            vec![
                Ok(b"abc".to_vec()),
                Ok(b"defg".to_vec()),
                Ok(b"hi".to_vec())
            ],
            5,
            0
        ),
        (b"abcde".to_vec(), 4)
    );
    // a tail keeps the last bytes, the middle is counted
    assert_eq!(
        read(vec![Ok(b"abcdefgh".to_vec()), Ok(b"ij".to_vec())], 3, 2),
        (b"abcij".to_vec(), 5)
    );
    assert_eq!(
        read(vec![Ok(b"abcdef".to_vec())], 3, 3),
        (b"abcdef".to_vec(), 0)
    );
    assert_eq!(
        read(vec![Ok(b"abcdefg".to_vec())], 3, 3),
        (b"abcefg".to_vec(), 1)
    );
    // nothing at all
    assert_eq!(read(vec![], 3, 2), (vec![], 0));
    // a head of zero keeps only the tail
    assert_eq!(
        read(vec![Ok(b"abcdef".to_vec())], 0, 2),
        (b"ef".to_vec(), 4)
    );
}

#[test]
fn an_interrupted_read_is_retried_and_any_other_error_ends_the_capture() {
    let kept = read_pipe(
        script(vec![Ok(b"ab".to_vec()), interrupted(), Ok(b"cd".to_vec())]),
        10,
        0,
    )
    .unwrap();
    assert_eq!(kept.bytes, b"abcd");
    let failed = read_pipe(
        script(vec![
            Ok(b"ab".to_vec()),
            Err(io::ErrorKind::BrokenPipe.into()),
        ]),
        10,
        0,
    );
    assert_eq!(
        failed.err().map(|e| e.kind()),
        Some(io::ErrorKind::BrokenPipe)
    );
    // the same for the streaming reader
    let (tx, rx) = std::sync::mpsc::sync_channel(8);
    stream_stdout(
        script(vec![Ok(b"ab".to_vec()), interrupted(), Ok(b"cd".to_vec())]),
        &tx,
    );
    let events: Vec<_> = rx.try_iter().collect();
    assert!(matches!(&events[0], StreamEvent::Chunk(bytes) if bytes == b"ab"));
    assert!(matches!(&events[1], StreamEvent::Chunk(bytes) if bytes == b"cd"));
    assert!(matches!(&events[2], StreamEvent::Stdout(Ok(()))));
    assert_eq!(events.len(), 3);
    let (tx, rx) = std::sync::mpsc::sync_channel(8);
    stream_stdout(script(vec![Err(io::ErrorKind::BrokenPipe.into())]), &tx);
    assert!(matches!(rx.try_recv(), Ok(StreamEvent::Stdout(Err(_)))));
}

#[test]
fn a_missing_program_is_a_spawn_error_for_both_runners() {
    let (token, _handle) = CancelToken::standalone();
    let result = capture_with(
        &mut Command::new("/nonexistent/strop-test-program"),
        &token,
        &CapturePolicy::default(),
        crate::cap::mint_host_caps().clock,
    );
    assert!(matches!(result, Err(CaptureError::Spawn(_))));
    let result = stream_with(
        &mut Command::new("/nonexistent/strop-test-program"),
        &token,
        &StreamPolicy {
            stderr_limit: 10,
            stderr_tail: 0,
            deadline: Duration::from_secs(5),
            hold_stdin: false,
        },
        crate::cap::mint_host_caps().clock,
        |_| Ok::<(), ()>(()),
    );
    assert!(matches!(result, Err(StreamError::Spawn(_))));
}

#[test]
fn a_child_that_closes_its_pipes_early_is_still_waited_for() {
    let output = run_capture(
        "echo before; exec >&- 2>&-; sleep 0.3",
        CapturePolicy::default(),
    )
    .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"before\n");
}

#[test]
fn input_the_child_never_reads_is_reported_not_lost() {
    static BIG: [u8; 1 << 20] = [b'x'; 1 << 20];
    static CHUNKS: [&[u8]; 1] = [&BIG];
    let output = run_capture(
        "exit 0",
        policy(StdinPolicy::HeldInput(&CHUNKS), Duration::from_secs(10)),
    )
    .unwrap();
    assert!(output.status.success());
    assert!(
        output.stdin_error.is_some(),
        "the writer's failure is reported"
    );
}

#[test]
fn a_streamed_child_that_closes_its_pipes_early_is_still_waited_for() {
    let (token, _handle) = CancelToken::standalone();
    let mut seen = Vec::new();
    let result = stream_with(
        &mut sh("echo before; exec >&- 2>&-; sleep 0.3"),
        &token,
        &StreamPolicy {
            stderr_limit: 10,
            stderr_tail: 0,
            deadline: Duration::from_secs(10),
            hold_stdin: false,
        },
        crate::cap::mint_host_caps().clock,
        |chunk| {
            seen.extend_from_slice(chunk);
            Ok::<(), ()>(())
        },
    );
    assert!(result.is_ok());
    assert_eq!(seen, b"before\n");
}
