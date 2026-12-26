use std::{
    io,
    process::{Child, Command, ExitStatus},
    thread,
    time::{Duration, Instant},
};

const POLL_INTERVAL: Duration = Duration::from_millis(20);

pub fn wait_until(child: &mut Child, deadline: Instant) -> io::Result<Option<ExitStatus>> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        thread::sleep(remaining.min(POLL_INTERVAL));
    }
}

pub fn status_until(command: &mut Command, deadline: Instant) -> io::Result<ExitStatus> {
    if Instant::now() >= deadline {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "deadline elapsed before spawn",
        ));
    }
    let mut child = command.spawn()?;
    match wait_until(&mut child, deadline) {
        Ok(Some(status)) => Ok(status),
        result => {
            // Reap a killed child when possible, but never turn a timeout
            // into an unbounded wait (e.g. a child in uninterruptible I/O).
            let kill = child.kill();
            let reaped = matches!(
                wait_until(&mut child, Instant::now() + Duration::from_millis(200)),
                Ok(Some(_))
            );
            result?;
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "pid {} timed out (kill={kill:?}, reaped={reaped})",
                    child.id()
                ),
            ))
        }
    }
}

/// Once STOP is attempted, always run restoration, including on a partial
/// stop or a failed post-fs-data phase. Keep both results for diagnostics.
pub fn with_restoration<T, E, R, F, G>(
    state: &mut T,
    stopped_phase: F,
    restore: G,
) -> (Result<(), E>, R)
where
    F: FnOnce(&mut T) -> Result<(), E>,
    G: FnOnce(&mut T) -> R,
{
    let phase = stopped_phase(state);
    let restoration = restore(state);
    (phase, restoration)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_after_post_fs_error() {
        let mut steps = Vec::new();
        let (phase, recovery) = with_restoration(
            &mut steps,
            |steps| {
                steps.extend(["stop", "post-fs-data"]);
                Err("post-fs-data failed")
            },
            |steps| {
                steps.push("start");
                Ok::<_, &str>(())
            },
        );
        assert_eq!(steps, ["stop", "post-fs-data", "start"]);
        assert_eq!(phase, Err("post-fs-data failed"));
        assert_eq!(recovery, Ok(()));
    }

    #[test]
    fn keeps_both_failures_after_partial_stop() {
        let mut started = false;
        let (phase, recovery) = with_restoration(
            &mut started,
            |_| Err("stop failed"),
            |started| {
                *started = true;
                Err::<(), _>("core services still missing")
            },
        );
        assert!(started);
        assert_eq!(phase, Err("stop failed"));
        assert_eq!(recovery, Err("core services still missing"));
    }

    #[test]
    fn hung_start_times_out_and_retry_runs() {
        let begin = Instant::now();
        let error = status_until(
            Command::new("sleep").arg("8"),
            begin + Duration::from_millis(150),
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(begin.elapsed() < Duration::from_secs(2));
        assert!(
            status_until(
                &mut Command::new("true"),
                Instant::now() + Duration::from_secs(1)
            )
            .unwrap()
            .success()
        );
    }

    #[test]
    fn nonzero_status_is_preserved() {
        let status = status_until(
            Command::new("sh").args(["-c", "exit 17"]),
            Instant::now() + Duration::from_secs(1),
        )
        .unwrap();
        assert_eq!(status.code(), Some(17));
    }

    #[test]
    fn expired_budget_does_not_spawn() {
        let error = status_until(&mut Command::new("/nonexistent"), Instant::now()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }
}
