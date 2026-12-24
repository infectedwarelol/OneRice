use crate::process;
use serde_json::Value;

const MAXIMUM_BYTES: &str = "16777216";

pub async fn fetch(url: &str, body: Option<&Value>) -> Result<String, String> {
    let mut arguments: Vec<String> = [
        "-q",
        "--silent",
        "--show-error",
        "--fail",
        "--compressed",
        "--proto",
        "=https",
        "--connect-timeout",
        "10",
        "--max-time",
        "30",
        "--max-filesize",
        MAXIMUM_BYTES,
        "--user-agent",
        "onerice",
    ]
    .map(str::to_owned)
    .into();
    if let Some(body) = body {
        arguments.extend([
            "--header".to_owned(),
            "Content-Type: application/json".to_owned(),
            "--data-raw".to_owned(),
            body.to_string(),
        ]);
    }
    arguments.extend(["--url".to_owned(), url.to_owned()]);
    let output = process::output("curl", arguments).await?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    Err(match output.status.code() {
        Some(5..=7) => "No connection to the server".to_owned(),
        Some(28) => "The server did not answer in time".to_owned(),
        _ => {
            process::failure_line(&output.stderr).unwrap_or_else(|| "The request failed".to_owned())
        }
    })
}

pub async fn fetch_json(url: &str, body: Option<&Value>) -> Result<Value, String> {
    serde_json::from_str(&fetch(url, body).await?)
        .map_err(|_| "The server returned an unexpected answer".to_owned())
}
