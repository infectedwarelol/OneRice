use crate::text::clean_line;
use futures_util::StreamExt;
use inotify::{Inotify, WatchMask};
use rustix::process::{Pid, Signal, kill_process_group};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::process::Command;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);
const MAXIMUM_LINE: usize = 16 * 1024;

static NEXT_LOG: AtomicU64 = AtomicU64::new(0);

pub struct Output {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

pub fn command<I, A>(program: &str, arguments: I) -> Command
where
    I: IntoIterator<Item = A>,
    A: AsRef<std::ffi::OsStr>,
{
    let mut command = Command::new(program);
    command
        .args(arguments)
        .env("LC_ALL", "C")
        .stdin(Stdio::null());
    command
}

pub fn missing(program: &str, error: &io::Error) -> String {
    if error.kind() == io::ErrorKind::NotFound {
        format!("{program} is not installed")
    } else {
        format!("Could not run {program}: {error}")
    }
}

pub async fn output<I, A>(program: &str, arguments: I) -> Result<Output, String>
where
    I: IntoIterator<Item = A>,
    A: AsRef<std::ffi::OsStr>,
{
    let output = command(program, arguments)
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|error| missing(program, &error))?;
    Ok(Output {
        status: output.status,
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

pub async fn checked<I, A>(program: &str, arguments: I) -> Result<String, String>
where
    I: IntoIterator<Item = A>,
    A: AsRef<std::ffi::OsStr>,
{
    let output = output(program, arguments).await?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(failure_line(&output.stderr)
            .unwrap_or_else(|| format!("{program} failed ({})", output.status)))
    }
}

pub fn failure_line(text: &str) -> Option<String> {
    let lines: Vec<_> = text
        .lines()
        .map(clean_line)
        .filter(|line| !line.is_empty())
        .collect();
    lines
        .iter()
        .find(|line| {
            let line = line.to_ascii_lowercase();
            line.contains("error:") || line.starts_with("fatal:")
        })
        .or(lines.last())
        .cloned()
}

struct GroupGuard(Option<Pid>);

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if let Some(group) = self.0 {
            let _ = kill_process_group(group, Signal::TERM);
        }
    }
}

struct LogFile {
    path: PathBuf,
    reader: File,
    pending: Vec<u8>,
    failure: Option<String>,
    last: Option<String>,
}

impl LogFile {
    fn create() -> io::Result<(Self, File)> {
        let directory =
            std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
        let path = directory.join(format!(
            "onerice-job-{}-{}.log",
            std::process::id(),
            NEXT_LOG.fetch_add(1, Ordering::Relaxed)
        ));
        let writer = OpenOptions::new()
            .append(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let reader = File::open(&path)?;
        let log = Self {
            path,
            reader,
            pending: Vec::new(),
            failure: None,
            last: None,
        };
        Ok((log, writer))
    }

    fn advance(&mut self) -> Option<String> {
        let mut bytes = Vec::new();
        self.reader.read_to_end(&mut bytes).ok()?;
        self.pending.extend_from_slice(&bytes);
        let end = self
            .pending
            .iter()
            .rposition(|byte| matches!(byte, b'\n' | b'\r'))
            .map_or(0, |position| position + 1);
        let end = if end == 0 && self.pending.len() > MAXIMUM_LINE {
            self.pending.len()
        } else {
            end
        };
        let complete: Vec<u8> = self.pending.drain(..end).collect();
        self.record(&String::from_utf8_lossy(&complete))
    }

    fn finish(&mut self) {
        self.advance();
        let rest = std::mem::take(&mut self.pending);
        self.record(&String::from_utf8_lossy(&rest));
    }

    fn record(&mut self, text: &str) -> Option<String> {
        let mut newest = None;
        for line in text.split(['\n', '\r']).map(clean_line) {
            if line.is_empty() {
                continue;
            }
            if self.failure.is_none() && line.to_ascii_lowercase().contains("error:") {
                self.failure = Some(line.clone());
            }
            newest = Some(line);
        }
        if newest.is_some() {
            self.last.clone_from(&newest);
        }
        newest
    }
}

impl Drop for LogFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OnAbandon {
    Terminate,
    LeaveRunning,
}

pub async fn run_job(
    mut command: Command,
    program: &str,
    on_abandon: OnAbandon,
    mut progress: impl FnMut(String),
) -> Result<(), String> {
    let describe = |error: io::Error| format!("Could not prepare {program}: {error}");
    let (mut log, writer) = LogFile::create().map_err(describe)?;
    let inotify = Inotify::init().map_err(describe)?;
    inotify
        .watches()
        .add(&log.path, WatchMask::MODIFY)
        .map_err(describe)?;
    let mut changes = inotify.into_event_stream([0u8; 1024]).map_err(describe)?;
    let error_writer = writer.try_clone().map_err(describe)?;
    let mut child = command
        .stdout(writer)
        .stderr(error_writer)
        .process_group(0)
        .spawn()
        .map_err(|error| missing(program, &error))?;
    drop(command);
    let group = child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .and_then(Pid::from_raw);
    let mut guard = GroupGuard(group.filter(|_| on_abandon == OnAbandon::Terminate));
    let status = loop {
        tokio::select! {
            status = child.wait() => {
                break status.map_err(describe)?;
            }
            Some(_) = changes.next() => {
                if let Some(line) = log.advance() {
                    progress(line);
                }
                tokio::select! {
                    () = tokio::time::sleep(PROGRESS_INTERVAL) => {}
                    status = child.wait() => break status.map_err(describe)?,
                }
            }
        }
    };
    guard.0 = None;
    log.finish();
    if status.success() {
        return Ok(());
    }
    if program == "pkexec" && matches!(status.code(), Some(126 | 127)) {
        return Err("Authorization was not granted".to_owned());
    }
    Err(log
        .failure
        .take()
        .or_else(|| log.last.take())
        .unwrap_or_else(|| format!("{program} failed ({status})")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn jobs_report_progress_and_failures() {
        let mut lines = Vec::new();
        let script = "echo one; sleep 0.3; echo two; sleep 0.3";
        run_job(
            command("sh", ["-c", script]),
            "sh",
            OnAbandon::Terminate,
            |line| lines.push(line),
        )
        .await
        .unwrap();
        assert_eq!(lines, ["one", "two"]);

        let failure = run_job(
            command("sh", ["-c", "echo 'error: broken' >&2; echo later; exit 3"]),
            "sh",
            OnAbandon::Terminate,
            |_| {},
        )
        .await;
        assert_eq!(failure, Err("error: broken".to_owned()));

        let absent = run_job(
            command("onerice-does-not-exist", [""; 0]),
            "onerice-does-not-exist",
            OnAbandon::Terminate,
            |_| {},
        )
        .await;
        assert_eq!(
            absent,
            Err("onerice-does-not-exist is not installed".to_owned())
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn abandoned_jobs_are_terminated() {
        let root = crate::testing::directory("abandoned");
        let marker = root.join("marker");
        let script = format!("(sleep 0.6; touch '{}') & wait", marker.display());
        let job = run_job(
            command("sh", ["-c", script.as_str()]),
            "sh",
            OnAbandon::Terminate,
            |_| {},
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(200), job)
                .await
                .is_err()
        );
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert!(!marker.exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
