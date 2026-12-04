use serde::{Deserialize, Serialize};
use std::future::Future;
use std::io::{self, Read, Write};
use std::process::{ExitCode, ExitStatus, Stdio};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::sync::Semaphore;

mod engine;

const WORKER_FLAG: &str = "--internal-script-worker";
const MAX_SOURCE_BYTES: usize = 64 * 1024;
const MAX_RESPONSE_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_RESPONSE_HEADER_BYTES: usize = 128 * 1024;
const MAX_CAPTURE_BYTES: usize = 64 * 1024;
const MAX_ENTRY_BYTES: usize = 8 * 1024;
const MAX_LOGS: usize = 500;
const MAX_TEST_RESULTS: usize = 500;
// JSON escapes a single ASCII control byte to at most 6 bytes. Allow room for the record keys.
const MAX_WORKER_OUTPUT: u64 =
    (6 * (MAX_CAPTURE_BYTES + MAX_ENTRY_BYTES) + 128 * (MAX_LOGS + MAX_TEST_RESULTS + 1)) as u64;
const WORKER_TIMEOUT: Duration = Duration::from_secs(2);
const TIME_LIMIT_ERROR: &str = "Script exceeded the execution time limit.";

static WORKER_SLOTS: Semaphore = Semaphore::const_new(2);

#[derive(Debug, thiserror::Error)]
pub enum ScriptError {
    #[error("JS execution error: {0}")]
    Execution(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestResult {
    pub name: String,
    pub passed: bool,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScriptOutput {
    pub logs: Vec<String>,
    pub test_results: Vec<TestResult>,
    pub error: Option<String>,
}

impl ScriptOutput {
    pub fn failure(&self) -> Option<String> {
        self.error.clone().or_else(|| {
            self.test_results
                .iter()
                .find(|result| !result.passed)
                .map(|result| format!("{}: {}", result.name, result.message))
        })
    }

    fn with_error(message: &str) -> Self {
        Self {
            error: Some(message.to_string()),
            ..Self::default()
        }
    }
}

pub async fn run_test_script(
    script: &str,
    response_body: &str,
    response_status: u16,
    response_headers: &str,
) -> Result<ScriptOutput, ScriptError> {
    if script.len() > MAX_SOURCE_BYTES {
        return Ok(ScriptOutput::with_error("Script source exceeds 64 KiB."));
    }
    if script.trim().is_empty() {
        return Ok(ScriptOutput::default());
    }
    if response_body.len() > MAX_RESPONSE_BODY_BYTES {
        return Ok(ScriptOutput::with_error(
            "Script response body exceeds 4 MiB.",
        ));
    }
    if response_headers.len() > MAX_RESPONSE_HEADER_BYTES {
        return Ok(ScriptOutput::with_error(
            "Script response headers exceed 128 KiB.",
        ));
    }

    let _slot = tokio::time::timeout(WORKER_TIMEOUT, WORKER_SLOTS.acquire())
        .await
        .map_err(|_| ScriptError::Execution("Script workers are busy. Try again.".to_string()))?
        .map_err(|error| ScriptError::Execution(error.to_string()))?;
    let executable = std::env::current_exe().map_err(worker_io_error)?;
    let mut command = Command::new(executable);
    command
        .arg(WORKER_FLAG)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let mut child = command.spawn().map_err(worker_io_error)?;
    let mut input = child.stdin.take().expect("script worker stdin was piped");
    let mut output = child
        .stdout
        .take()
        .expect("script worker stdout was piped")
        .take(MAX_WORKER_OUTPUT + 1);
    let mut bytes = Vec::new();

    let exchange = async {
        let send = async move {
            input.write_u16(response_status).await?;
            for field in [script, response_body, response_headers] {
                input.write_u32(field.len() as u32).await?;
                input.write_all(field.as_bytes()).await?;
            }
            input.shutdown().await
        };
        let receive = async {
            output.read_to_end(&mut bytes).await?;
            if bytes.len() as u64 > MAX_WORKER_OUTPUT {
                return Err(io::Error::other("script worker output limit exceeded"));
            }
            Ok(())
        };
        tokio::try_join!(send, receive).map(|_| ())
    };

    match supervise_worker(&mut child, exchange, WORKER_TIMEOUT).await? {
        None => Ok(ScriptOutput::with_error(TIME_LIMIT_ERROR)),
        Some(status) if status.success() => serde_json::from_slice(&bytes).map_err(|error| {
            ScriptError::Execution(format!("Invalid script worker output: {error}"))
        }),
        Some(status) => Err(ScriptError::Execution(format!(
            "Script worker stopped unexpectedly ({status})."
        ))),
    }
}

async fn supervise_worker(
    child: &mut Child,
    exchange: impl Future<Output = io::Result<()>>,
    timeout: Duration,
) -> Result<Option<ExitStatus>, ScriptError> {
    let result =
        tokio::time::timeout(timeout, async { tokio::try_join!(exchange, child.wait()) }).await;
    match result {
        Err(_) => {
            child.kill().await.map_err(worker_io_error)?;
            Ok(None)
        }
        Ok(Err(error)) => {
            child.kill().await.map_err(worker_io_error)?;
            Err(worker_io_error(error))
        }
        Ok(Ok(((), status))) => Ok(Some(status)),
    }
}

fn worker_io_error(error: io::Error) -> ScriptError {
    ScriptError::Execution(format!("Script worker I/O failed: {error}"))
}

/// Called before CLI parsing or desktop initialization. A worker only reads its private
/// input stream, runs one script, writes its results, and exits.
pub fn run_script_worker_if_requested() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|arg| arg != WORKER_FLAG) {
        return None;
    }
    if args.next().is_some() {
        return Some(ExitCode::FAILURE);
    }

    let result = read_worker_input(io::stdin().lock()).and_then(|input| {
        let output = engine::run_engine(&input.source, &input.body, input.status, &input.headers)
            .unwrap_or_else(|error| ScriptOutput::with_error(&error.to_string()));
        let mut stdout = io::stdout().lock();
        serde_json::to_writer(&mut stdout, &output)?;
        stdout.flush()
    });
    Some(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    })
}

struct WorkerInput {
    status: u16,
    source: String,
    body: String,
    headers: String,
}

fn read_worker_input(mut input: impl Read) -> io::Result<WorkerInput> {
    let mut status = [0; 2];
    input.read_exact(&mut status)?;
    Ok(WorkerInput {
        status: u16::from_be_bytes(status),
        source: read_worker_field(&mut input, MAX_SOURCE_BYTES)?,
        body: read_worker_field(&mut input, MAX_RESPONSE_BODY_BYTES)?,
        headers: read_worker_field(&mut input, MAX_RESPONSE_HEADER_BYTES)?,
    })
}

fn read_worker_field(input: &mut impl Read, max_bytes: usize) -> io::Result<String> {
    let mut size = [0; 4];
    input.read_exact(&mut size)?;
    let size = u32::from_be_bytes(size) as usize;
    if size > max_bytes {
        return Err(io::Error::other("script worker input limit exceeded"));
    }
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes)?;
    String::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_input_checks_the_declared_length_before_allocating() {
        let declared_length = (MAX_SOURCE_BYTES + 1) as u32;
        let input = [
            200_u16.to_be_bytes().as_slice(),
            &declared_length.to_be_bytes(),
        ]
        .concat();
        let error = read_worker_input(input.as_slice()).err().unwrap();
        assert_eq!(error.to_string(), "script worker input limit exceeded");
    }

    #[tokio::test]
    async fn empty_script_needs_no_worker_and_large_source_errors() {
        let empty = run_test_script(" ", "", 0, "{}").await.unwrap();
        assert!(empty.failure().is_none());
        let source = " ".repeat(MAX_SOURCE_BYTES + 1);
        let output = run_test_script(&source, "", 0, "{}").await.unwrap();
        assert_eq!(
            output.error.as_deref(),
            Some("Script source exceeds 64 KiB.")
        );
    }

    const WAIT_FIXTURE_ENV: &str = "API900_SCRIPT_WORKER_WAIT_FIXTURE";

    #[test]
    fn worker_wait_fixture() {
        if std::env::var_os(WAIT_FIXTURE_ENV).is_some() {
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    #[tokio::test]
    async fn watchdog_terminates_and_reaps_worker_on_deadline() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "scripting::tests::worker_wait_fixture"])
            .env(WAIT_FIXTURE_ENV, "1")
            .stdout(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let completion = supervise_worker(
            &mut child,
            std::future::ready(Ok(())),
            Duration::from_millis(50),
        )
        .await
        .unwrap();
        assert!(completion.is_none());
        assert!(child.try_wait().unwrap().is_some());
    }
}
