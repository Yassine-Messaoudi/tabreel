//! The actions an agent can take. Every one of them becomes a step in the replay.
use crate::chrome::Chrome;
use crate::replay::{Replay, Step};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PAGE_CHARS: usize = 12_000;

pub struct Session {
    chrome: Chrome,
    replay: Replay,
    /// Size of the last page: its code, and what we made of it.
    pub html_size: u64,
    pub text_size: usize,
}

fn arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args[name].as_str().ok_or_else(|| format!("Missing \"{name}\"."))
}

impl Session {
    pub fn start(show_window: bool, replays: &Path) -> Result<Self, String> {
        Ok(Session { chrome: Chrome::launch(show_window)?, replay: Replay::new(replays)?, html_size: 0, text_size: 0 })
    }

    pub fn replay_path(&self) -> PathBuf {
        self.replay.path.clone()
    }

    /// Does one action, records it whether it worked or not, and returns what the agent should see.
    pub fn act(&mut self, action: &str, args: &Value) -> Result<String, String> {
        let started = Instant::now();
        let mut step = Step { action: action.into(), at_ms: self.replay.elapsed_ms(), ..Step::default() };
        let mut result = self.perform(action, args, &mut step);
        if result.is_ok() && !matches!(action, "note" | "snapshot" | "expect") {
            result = self.settle(&mut step);
        }
        step.ms = started.elapsed().as_millis() as u64;

        let page = self.chrome.eval("__tr.snapshot()");
        if let Ok(page) = &page {
            step.url = page["url"].as_str().unwrap_or_default().into();
            step.title = page["title"].as_str().unwrap_or_default().into();
            step.saw = page["text"].as_str().unwrap_or_default().into();
            self.html_size = page["html"].as_u64().unwrap_or(0);
        }
        self.text_size = step.saw.chars().count();
        step.after = self.picture();
        step.status = self.chrome.status;
        step.warnings.extend(self.chrome.take_warnings());
        if let Some(status) = step.status.filter(|s| *s >= 400 && action == "open") {
            step.warnings.push(format!("The site answered with error {status}."));
        }
        step.error = result.as_ref().err().cloned();

        let offset = args["offset"].as_u64().unwrap_or(0) as usize;
        let mut answer = String::new();
        for w in &step.warnings {
            answer += &format!("Warning: {w}\n");
        }
        match &page {
            Ok(_) => answer += &format!("Page: {}\nURL: {}\n\n{}", step.title, step.url, window(&step.saw, offset)),
            Err(e) => answer += &format!("The page could not be read: {e}"),
        }
        if let Err(e) = self.replay.add(step) {
            answer += &format!("\n\nWarning: the replay could not be saved: {e}");
        }
        match result {
            // The page did not change, so there is no point in sending it again.
            Ok(()) if action == "note" => Ok("Noted.".into()),
            Ok(()) => Ok(answer),
            Err(e) => Err(format!("{e}\n\n{answer}")),
        }
    }

    fn picture(&mut self) -> Option<String> {
        // Hide card numbers, codes and once-hidden passwords before every picture.
        self.chrome.eval("__tr.mask()").ok()?;
        let shot = self.chrome.call("Page.captureScreenshot", json!({"format": "jpeg", "quality": 60})).ok()?;
        shot["data"].as_str().map(String::from)
    }

    fn perform(&mut self, action: &str, args: &Value, step: &mut Step) -> Result<(), String> {
        match action {
            "open" => {
                let url = arg(args, "url")?.trim();
                let url = if url.contains("://") { url.to_string() } else { format!("https://{url}") };
                step.detail = url.clone();
                if !(url.starts_with("http://") || url.starts_with("https://")) {
                    return Err("Only http and https pages can be opened.".into());
                }
                self.chrome.status = None;
                let reply = self.chrome.call("Page.navigate", json!({"url": url}))?;
                match reply["errorText"].as_str().filter(|e| !e.is_empty()) {
                    Some(e) => Err(format!("Could not open {url}: {e}")),
                    None => Ok(()),
                }
            }
            "click" => {
                let spot = self.aim(arg(args, "target")?, step)?;
                let at = |kind: &str, buttons: u8| json!({"type": kind, "x": spot["x"], "y": spot["y"], "button": "left", "buttons": buttons, "clickCount": 1});
                self.chrome.call("Input.dispatchMouseEvent", json!({"type": "mouseMoved", "x": spot["x"], "y": spot["y"]}))?;
                self.chrome.call("Input.dispatchMouseEvent", at("mousePressed", 1))?;
                self.chrome.call("Input.dispatchMouseEvent", at("mouseReleased", 0))?;
                Ok(())
            }
            "type" => {
                let text = arg(args, "text")?;
                let spot = self.aim(arg(args, "target")?, step)?;
                let shown = if spot["secret"] == true { "••••••".to_string() } else { format!("\"{text}\"") };
                step.detail = format!("{shown} into {}", step.detail);
                let r = self.chrome.eval(&format!("__tr.focusField({}, {})", spot["ref"], json!(text)))?;
                if let Some(e) = r["error"].as_str() {
                    return Err(if spot["secret"] == true { "The hidden field did not accept that.".into() } else { e.into() });
                }
                if r["typed"] != true {
                    if text.is_empty() {
                        self.key("Backspace")?;
                    } else {
                        self.chrome.call("Input.insertText", json!({"text": text}))?;
                    }
                }
                if args["submit"] == true {
                    step.detail += ", then Enter";
                    self.key("Enter")?;
                }
                Ok(())
            }
            "press" => {
                let key = arg(args, "key")?;
                step.detail = key.into();
                self.key(key)
            }
            "scroll" => {
                let up = args["direction"] == "up";
                step.detail = if up { "up" } else { "down" }.into();
                let dy = if up { -600 } else { 600 };
                self.chrome.call("Input.dispatchMouseEvent", json!({"type": "mouseWheel", "x": 640, "y": 400, "deltaX": 0, "deltaY": dy}))?;
                Ok(())
            }
            "back" => {
                let h = self.chrome.call("Page.getNavigationHistory", json!({}))?;
                let i = h["currentIndex"].as_u64().unwrap_or(0) as usize;
                if i == 0 {
                    return Err("There is no earlier page.".into());
                }
                self.chrome.call("Page.navigateToHistoryEntry", json!({"entryId": h["entries"][i - 1]["id"]}))?;
                Ok(())
            }
            "expect" => {
                let text = arg(args, "text")?;
                step.detail = format!("\"{text}\"");
                let want = text.to_lowercase();
                let end = Instant::now() + Duration::from_secs(5);
                loop {
                    let page = self.chrome.eval("__tr.snapshot()")?;
                    if page["text"].as_str().unwrap_or("").to_lowercase().contains(&want) {
                        return Ok(());
                    }
                    if Instant::now() > end {
                        return Err(format!("The page does not show \"{text}\"."));
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
            "note" => {
                step.detail = arg(args, "text")?.into();
                Ok(())
            }
            "snapshot" => Ok(()),
            _ => Err(format!("Unknown action \"{action}\".")),
        }
    }

    /// Finds the target, scrolls to it, and takes the "before" picture that shows where the agent aimed.
    fn aim(&mut self, target: &str, step: &mut Step) -> Result<Value, String> {
        step.detail = target.into();
        let spot = self.chrome.eval(&format!("__tr.locate({})", json!(target)))?;
        if let Some(e) = spot["error"].as_str() {
            return Err(e.into());
        }
        step.detail = spot["name"].as_str().unwrap_or(target).into();
        step.before = self.picture();
        step.target = Some(spot["box"].clone());
        match spot["blocked"].as_str() {
            Some(by) => Err(format!("{} is covered by {by}. Close or move that first.", step.detail)),
            None => Ok(spot),
        }
    }

    fn key(&mut self, name: &str) -> Result<(), String> {
        let (key, code, text) = match name.to_lowercase().as_str() {
            "enter" => ("Enter", 13, "\r"),
            "tab" => ("Tab", 9, ""),
            "escape" | "esc" => ("Escape", 27, ""),
            "backspace" => ("Backspace", 8, ""),
            "delete" => ("Delete", 46, ""),
            "space" => (" ", 32, " "),
            "arrowleft" => ("ArrowLeft", 37, ""),
            "arrowup" => ("ArrowUp", 38, ""),
            "arrowright" => ("ArrowRight", 39, ""),
            "arrowdown" => ("ArrowDown", 40, ""),
            "pageup" => ("PageUp", 33, ""),
            "pagedown" => ("PageDown", 34, ""),
            "home" => ("Home", 36, ""),
            "end" => ("End", 35, ""),
            _ => return Err(format!("Unknown key \"{name}\". Use Enter, Tab, Escape, Backspace, Delete, Space, Home, End, PageUp, PageDown or an Arrow key.")),
        };
        let code_name = if key == " " { "Space" } else { key };
        let mut down = json!({"type": if text.is_empty() { "rawKeyDown" } else { "keyDown" }, "key": key, "code": code_name, "windowsVirtualKeyCode": code});
        if !text.is_empty() {
            down["text"] = json!(text);
        }
        self.chrome.call("Input.dispatchKeyEvent", down)?;
        self.chrome.call("Input.dispatchKeyEvent", json!({"type": "keyUp", "key": key, "code": code_name, "windowsVirtualKeyCode": code}))?;
        Ok(())
    }

    /// Waits until the page has loaded, its requests are done and it stopped changing.
    /// Never for long: some pages keep a request open forever.
    fn settle(&mut self, step: &mut Step) -> Result<(), String> {
        std::thread::sleep(Duration::from_millis(150));
        self.chrome.follow_tabs()?;
        let start = Instant::now();
        let (mut last, mut calm) = (Value::Null, 0);
        while calm < 3 {
            let state = self.chrome.eval("__tr.state()")?;
            let loaded = state["ready"] == "complete";
            calm = if loaded && !self.chrome.is_loading() && state["sig"] == last { calm + 1 } else { 0 };
            last = state["sig"].clone();
            let waited = start.elapsed().as_secs();
            if waited >= 10 || (loaded && waited >= 5) {
                if !loaded {
                    step.warnings.push("The page was still loading after 10 seconds.".into());
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        Ok(())
    }
}

/// Cuts long pages, and tells the agent how to read the rest.
fn window(text: &str, offset: usize) -> String {
    let total = text.chars().count();
    let part: String = text.chars().skip(offset).take(PAGE_CHARS).collect();
    let end = offset + part.chars().count();
    if end < total {
        format!("{part}\n\n(Showing {offset} to {end} of {total} characters. For more, use snapshot with offset {end}.)")
    } else {
        part
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_pages_are_cut_on_whole_characters() {
        let text = "é".repeat(PAGE_CHARS + 5);
        assert!(window(&text, 0).contains(&format!("offset {PAGE_CHARS}")));
        assert_eq!(window(&text, PAGE_CHARS), "é".repeat(5));
        assert_eq!(window("short", 99), "");
    }
}
