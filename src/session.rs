//! The actions an agent can take. Every one of them becomes a step in the replay.
use crate::chrome::Chrome;
use crate::replay::{Replay, Step};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PAGE_CHARS: usize = 8_000;
/// Shorter repeats are sent again: saying "unchanged" would not save anything.
const MIN_REPEAT: usize = 5;

pub struct Session {
    chrome: Chrome,
    replay: Replay,
    /// The last page: how long its code was, and all of its text.
    pub html_size: u64,
    pub text: String,
    /// The lines of the last page, and whether the agent has been sent each one.
    known: Vec<(String, bool)>,
}

fn arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    args[name].as_str().ok_or_else(|| format!("Missing \"{name}\"."))
}

impl Session {
    pub fn start(show_window: bool, replays: &Path, credit: bool) -> Result<Self, String> {
        Ok(Session { chrome: Chrome::launch(show_window)?, replay: Replay::new(replays, credit)?, html_size: 0, text: String::new(), known: vec![] })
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
        self.text.clone_from(&step.saw);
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
            // Notes answer with one word, so they must not count as having shown the page.
            Ok(_) if action == "note" && result.is_ok() => {}
            Ok(_) => {
                if action == "snapshot" {
                    self.known.clear();
                }
                let text = page_view(&step.saw, offset, &mut self.known);
                answer += &format!("Page: {}\nURL: {}\n\n{text}", step.title, step.url);
            }
            Err(e) => answer += &format!("The page could not be read: {e}"),
        }
        let reply = match result {
            // The page did not change, so there is no point in sending it again.
            Ok(()) if action == "note" => Ok("Noted.".to_string()),
            Ok(()) => Ok(answer),
            Err(e) => Err(format!("{e}\n\n{answer}")),
        };
        step.sent = reply.clone().unwrap_or_else(|e| e);
        match self.replay.add(step) {
            Ok(()) => reply,
            Err(e) => {
                let warn = |text: String| format!("{text}\n\nWarning: the replay could not be saved: {e}");
                reply.map(warn).map_err(warn)
            }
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

/// Writes the page for the agent. Parts it was already sent become one short line,
/// and long pages are cut, with a hint on how to read the rest.
fn page_view(text: &str, offset: usize, known: &mut Vec<(String, bool)>) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut sent = vec![false; lines.len()];
    let (mut out, mut room, mut at, mut i) = (String::new(), PAGE_CHARS, 0, 0);
    let mut next = None;
    while i < lines.len() {
        let len = lines[i].chars().count();
        if at + len < offset {
            at += len + 1;
            i += 1;
            continue;
        }
        let same = repeat_len(&lines[i..], known);
        if same >= MIN_REPEAT && at >= offset {
            out += &format!("(same {same} lines as before, from {} to {})\n", short(lines[i]), short(lines[i + same - 1]));
            for k in i..i + same {
                sent[k] = true;
                at += lines[k].chars().count() + 1;
            }
            i += same;
            continue;
        }
        let skip = offset.saturating_sub(at);
        let part: String = lines[i].chars().skip(skip).take(room).collect();
        let took = part.chars().count();
        out += &part;
        room -= took;
        if skip + took < len {
            next = Some(at + skip + took);
            break;
        }
        out.push('\n');
        sent[i] = skip == 0;
        at += len + 1;
        i += 1;
        if room == 0 && i < lines.len() {
            next = Some(at);
            break;
        }
    }
    *known = lines.iter().map(|l| l.to_string()).zip(sent).collect();
    let mut out = out.trim_end().to_string();
    if let Some(next) = next {
        out += &format!("\n\n(Stopped at character {next} of {}. For more, use snapshot with offset {next}.)", text.chars().count());
    }
    out
}

/// How many lines from here on the agent has already been sent, in the same order.
fn repeat_len(lines: &[&str], known: &[(String, bool)]) -> usize {
    (0..known.len())
        .filter(|&j| known[j].1 && known[j].0 == lines[0])
        .take(20)
        .map(|j| lines.iter().zip(&known[j..]).take_while(|(l, (k, seen))| *seen && *l == k).count())
        .max()
        .unwrap_or(0)
}

fn short(line: &str) -> String {
    let cut: String = line.chars().take(50).collect();
    if cut.len() < line.len() { cut + "…" } else { cut }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_pages_are_cut_on_whole_characters() {
        let text = "é".repeat(PAGE_CHARS + 5);
        assert!(page_view(&text, 0, &mut vec![]).contains(&format!("offset {PAGE_CHARS}")));
        assert_eq!(page_view(&text, PAGE_CHARS, &mut vec![]), "é".repeat(5));
        assert_eq!(page_view("short", 99, &mut vec![]), "");
    }

    #[test]
    fn reading_on_misses_nothing() {
        let text: String = (0..3000).map(|n| format!("line {n}\n")).collect();
        let (mut offset, mut all) = (0, String::new());
        loop {
            let view = page_view(&text, offset, &mut vec![]);
            let Some((part, rest)) = view.split_once("\n\n(Stopped") else {
                all += &view;
                break;
            };
            offset = rest.rsplit(' ').next().unwrap().trim_end_matches(".)").parse().unwrap();
            all += part;
            // The view trims the line break when it stops exactly between lines.
            if text.chars().nth(offset - 1) == Some('\n') {
                all.push('\n');
            }
        }
        assert_eq!(all, text.trim_end());
    }

    #[test]
    fn only_lines_already_sent_are_left_out() {
        let menu = "a\nb\nc\nd\ne\nf";
        let mut known = vec![];
        assert_eq!(page_view(menu, 0, &mut known), menu);
        assert_eq!(page_view(&format!("{menu}\nnew"), 0, &mut known), "(same 6 lines as before, from a to f)\nnew");
        // Another order is news.
        assert_eq!(page_view("f\ne\nd\nc\nb\na", 0, &mut known), "f\ne\nd\nc\nb\na");
        // Lines after the cut were never sent, so they must not count as known.
        let long = format!("{}\n{menu}", "x".repeat(PAGE_CHARS));
        page_view(&long, 0, &mut known);
        assert_eq!(page_view(menu, 0, &mut known), menu);
    }
}
