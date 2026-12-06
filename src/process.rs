use crate::{Error, Result};
use nix::errno::Errno;
use nix::fcntl::{FcntlArg, OFlag, fcntl};
use nix::poll::{PollFd, PollFlags, poll};
use nix::sys::signal::{Signal, kill, killpg};
use nix::sys::wait::{Id, WaitPidFlag, WaitStatus, waitid};
use nix::unistd::{Pid, pipe2};
use signal_hook::consts::{SIGINT, SIGTERM};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Signals(Arc<AtomicUsize>);
impl Signals {
    pub fn none() -> Self {
        Self(Arc::new(AtomicUsize::new(0)))
    }
    pub fn install() -> io::Result<Self> {
        let signals = Self::none();
        signal_hook::flag::register_usize(SIGINT, signals.0.clone(), SIGINT as usize)?;
        signal_hook::flag::register_usize(SIGTERM, signals.0.clone(), SIGTERM as usize)?;
        Ok(signals)
    }
    pub fn received(&self) -> Option<i32> {
        let signal = self.0.load(Ordering::Relaxed);
        (signal != 0).then_some(signal as i32)
    }
    pub fn check(&self) -> Result<()> {
        match self.received() {
            Some(signal) => Err(Error::interrupted(signal)),
            None => Ok(()),
        }
    }
    #[cfg(test)]
    pub(crate) fn pending(signal: i32) -> Self {
        Self(Arc::new(AtomicUsize::new(signal as usize)))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum CaptureFailure {
    Timeout,
    OutputLimit,
    Interrupted(i32),
}
#[derive(Debug)]
pub struct Captured {
    pub output: Vec<u8>,
    pub stderr: Vec<u8>,
    pub returncode: Option<i32>,
    pub failure: Option<CaptureFailure>,
}

#[derive(Clone, Copy)]
pub enum CaptureMode {
    Split,
    Merged,
    MergedWithGrace,
}

struct OwnedChild {
    child: Child,
    cleaned: bool,
}
impl OwnedChild {
    fn finished(&self) -> io::Result<bool> {
        // WNOWAIT leaves the leader unreaped: its PID cannot be reused before
        // we signal the group. Never probe with try_wait and then kill an old ID.
        match waitid(
            Id::Pid(Pid::from_raw(self.child.id() as i32)),
            WaitPidFlag::WEXITED | WaitPidFlag::WNOHANG | WaitPidFlag::WNOWAIT,
        ) {
            Ok(WaitStatus::StillAlive) => Ok(false),
            Ok(_) => Ok(true),
            Err(Errno::EINTR) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
    fn allow_shutdown(&self) -> io::Result<()> {
        match kill(Pid::from_raw(self.child.id() as i32), Signal::SIGTERM) {
            Ok(()) => (),
            Err(Errno::ESRCH) => return Ok(()),
            Err(error) => return Err(error.into()),
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        while !self.finished()? {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            std::thread::sleep(remaining.min(Duration::from_millis(10)));
        }
        Ok(())
    }
    fn stop(&mut self) -> io::Result<i32> {
        if self.cleaned {
            return Err(io::Error::other("child already cleaned"));
        }
        // Mark before waiting so Drop can never signal a reused process group.
        self.cleaned = true;
        let result = killpg(Pid::from_raw(self.child.id() as i32), Signal::SIGKILL);
        if let Err(error) = result
            && error != Errno::ESRCH
        {
            let _ = self.child.kill();
        }
        let status = self.child.wait()?;
        Ok(status
            .code()
            .unwrap_or_else(|| -status.signal().unwrap_or(1)))
    }
}
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if !self.cleaned {
            let _ = self.stop();
        }
    }
}

fn read_pipe() -> io::Result<(File, std::os::fd::OwnedFd)> {
    let (reader, writer) = pipe2(OFlag::O_CLOEXEC)?;
    fcntl(&reader, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
    Ok((File::from(reader), writer))
}

/// Spawns `command`, retrying briefly while its executable is still open for
/// writing (ETXTBSY). A just-written program stays busy until every process
/// forked meanwhile has exec'd and released the inherited descriptor; that
/// window is short, so a few bounded retries remove the race without masking
/// a missing or broken program.
fn spawn(command: &mut Command) -> io::Result<Child> {
    let mut delay = Duration::from_millis(5);
    for _ in 0..6 {
        match command.spawn() {
            Err(error) if error.raw_os_error() == Some(Errno::ETXTBSY as i32) => {
                std::thread::sleep(delay);
                delay *= 2;
            }
            outcome => return outcome,
        }
    }
    command.spawn()
}

/// Capture at most `limit` combined bytes. With merging enabled, both streams
/// share one kernel pipe, preserving write order rather than racing reader threads.
/// Grace lets a cooperating child clean up its own process groups before the
/// runner kills and reaps its group.
pub fn capture(
    command: &mut Command,
    timeout: Duration,
    limit: usize,
    signals: &Signals,
    mode: CaptureMode,
) -> io::Result<Captured> {
    let (mut output, writer) = read_pipe()?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(writer.try_clone()?))
        .process_group(0);
    let (mut errors, error_writer) = if !matches!(mode, CaptureMode::Split) {
        command.stderr(Stdio::from(writer));
        (None, None)
    } else {
        drop(writer);
        let (reader, writer) = read_pipe()?;
        (Some(reader), Some(writer))
    };
    if let Some(writer) = error_writer {
        command.stderr(Stdio::from(writer));
    }
    let child = spawn(command);
    // Command retains configured Stdio descriptors after spawn. Drop those
    // copies immediately, otherwise EOF cannot be observed on the reader.
    command.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = OwnedChild {
        child: child?,
        cleaned: false,
    };
    let mut captured = Captured {
        output: Vec::new(),
        stderr: Vec::new(),
        returncode: None,
        failure: None,
    };
    let deadline = Instant::now() + timeout;
    let mut output_open = true;
    let mut errors_open = errors.is_some();
    loop {
        if let Some(signal) = signals.received() {
            captured.failure = Some(CaptureFailure::Interrupted(signal));
            break;
        }
        if !child.cleaned && child.finished()? {
            captured.returncode = Some(child.stop()?);
        }
        if child.cleaned && !output_open && !errors_open {
            break;
        }
        if Instant::now() >= deadline {
            captured.failure = Some(CaptureFailure::Timeout);
            break;
        }
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(50));
        let mut pollers = Vec::new();
        if output_open {
            pollers.push(PollFd::new(
                output.as_fd(),
                PollFlags::POLLIN | PollFlags::POLLHUP,
            ));
        }
        if errors_open {
            pollers.push(PollFd::new(
                errors.as_ref().expect("open stderr").as_fd(),
                PollFlags::POLLIN | PollFlags::POLLHUP,
            ));
        }
        if pollers.is_empty() {
            std::thread::sleep(remaining);
            continue;
        }
        match poll(&mut pollers, remaining.as_millis().max(1) as u16) {
            Ok(_) => {}
            Err(Errno::EINTR) => continue,
            Err(error) => return Err(error.into()),
        }
        drop(pollers);
        for (pipe, bytes, open) in [(&mut output, &mut captured.output, &mut output_open)]
            .into_iter()
            .chain(
                errors
                    .as_mut()
                    .map(|pipe| (pipe, &mut captured.stderr, &mut errors_open)),
            )
        {
            if !*open {
                continue;
            }
            let mut buffer = [0_u8; 65536];
            // One read per stream keeps cancellation/deadline checks responsive
            // even when a child writes continuously.
            match pipe.read(&mut buffer) {
                Ok(0) => *open = false,
                Ok(count) => {
                    // The other stream's size is accounted below between reads.
                    let room = limit.saturating_sub(bytes.len());
                    bytes.extend_from_slice(&buffer[..count.min(room)]);
                    if count > room {
                        captured.failure = Some(CaptureFailure::OutputLimit);
                    }
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(error) => return Err(error),
            }
        }
        if captured.output.len() + captured.stderr.len() > limit {
            let available = limit.saturating_sub(captured.output.len());
            captured.stderr.truncate(available);
            captured.failure = Some(CaptureFailure::OutputLimit);
        }
        if captured.failure.is_some() {
            break;
        }
    }
    if !child.cleaned {
        if matches!(mode, CaptureMode::MergedWithGrace) {
            child.allow_shutdown()?;
        }
        captured.returncode = Some(child.stop()?);
    }
    Ok(captured)
}
