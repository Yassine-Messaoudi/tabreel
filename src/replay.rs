//! Writes the whole session into one HTML file that opens anywhere, offline.
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub struct Step {
    pub action: String,
    pub detail: String,
    pub error: Option<String>,
    pub warnings: Vec<String>,
    pub at_ms: u64,
    pub ms: u64,
    pub url: String,
    pub title: String,
    pub status: Option<u64>,
    /// The whole page as text. The agent may have been sent only part of it.
    pub saw: String,
    /// The exact answer the agent got.
    pub sent: String,
    /// JPEG pictures, base64. `before` exists when the agent aimed at something.
    pub before: Option<String>,
    pub after: Option<String>,
    pub target: Option<Value>,
}

pub struct Replay {
    pub path: PathBuf,
    started: Instant,
    date: String,
    credit: bool,
    steps: Vec<Value>,
}

impl Replay {
    pub fn new(dir: &Path, credit: bool) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
        let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let date = utc(now.as_secs());
        let name = date.replace(' ', "_").replace(':', "-");
        let path = dir.join(format!("{name}_{:03}_{}.html", now.subsec_millis(), std::process::id()));
        Ok(Replay { path, started: Instant::now(), date, credit, steps: vec![] })
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Saves after every step, so a crash still leaves a replay behind.
    pub fn add(&mut self, s: Step) -> Result<(), String> {
        self.steps.push(json!({
            "action": s.action, "detail": s.detail, "error": s.error, "warnings": s.warnings,
            "at": s.at_ms, "ms": s.ms, "url": s.url, "title": s.title, "status": s.status, "saw": s.saw, "sent": s.sent,
            "before": s.before, "after": s.after, "target": s.target,
        }));
        std::fs::write(&self.path, render(&self.date, self.credit, &self.steps)).map_err(|e| e.to_string())
    }
}

fn render(date: &str, credit: bool, steps: &[Value]) -> String {
    // Page text goes inside a script tag, so "<" must never appear as itself.
    let data = json!({"date": date, "credit": credit, "steps": steps}).to_string().replace('<', "\\u003c");
    include_str!("replay.html").replacen("__DATA__", &data, 1)
}

/// Seconds since 1970 to "YYYY-MM-DD HH:MM:SS" (UTC).
fn utc(secs: u64) -> String {
    let (days, s) = ((secs / 86400) as i64, secs % 86400);
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{:02} {:02}:{:02}:{:02}", doy - (153 * mp + 2) / 5 + 1, s / 3600, s % 3600 / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right() {
        assert_eq!(utc(0), "1970-01-01 00:00:00");
        assert_eq!(utc(951_782_400), "2000-02-29 00:00:00");
        assert_eq!(utc(1_798_214_399), "2026-12-25 15:59:59");
    }

    #[test]
    fn page_text_cannot_break_out_of_the_replay() {
        let html = render("now", true, &[json!({"saw": "</script><script>alert(1)</script>"})]);
        assert!(!html.contains("</script><script>alert"));
        assert!(html.contains("\\u003c/script>"));
    }
}
