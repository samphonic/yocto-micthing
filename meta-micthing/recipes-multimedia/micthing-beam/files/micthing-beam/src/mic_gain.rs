//! Mic gain goes through `micthing-mic-gain` (the one entry point: it also persists).

use tokio::process::Command;

const TOOL: &str = "micthing-mic-gain";

async fn call(args: &[&str]) -> Result<f64, String> {
    let out = Command::new(TOOL)
        .args(args)
        .output()
        .await
        .map_err(|e| format!("{TOOL}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{TOOL} {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    // the tool prints the resulting gain in dB on its last line
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .last()
        .and_then(|l| l.trim().parse::<f64>().ok())
        .ok_or_else(|| format!("{TOOL}: unexpected output {text:?}"))
}

pub async fn get() -> Result<f64, String> {
    call(&["get"]).await
}

pub async fn set(db: f64) -> Result<f64, String> {
    call(&["set", &format!("{:.1}", db.clamp(-10.0, 40.0))]).await
}
