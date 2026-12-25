//! Starts a private Chrome and talks to it over the DevTools protocol.
use crate::ws::Socket;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const CALL_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Chrome {
    ws: Socket,
    process: Process,
    next_id: u64,
    session: String,
    /// The current tab. For a page this is also the id of its main frame.
    pub target: String,
    known_tabs: Vec<String>,
    /// HTTP status of the last main document.
    pub status: Option<u64>,
    /// Requests for page content that have not finished yet.
    loading: HashSet<String>,
    /// Page errors and dialogs seen since the last `take_warnings`.
    warnings: Vec<String>,
}

/// Owns the browser process and its throwaway profile, and removes both.
struct Process {
    child: Child,
    profile: PathBuf,
}

impl Drop for Process {
    fn drop(&mut self) {
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end && matches!(self.child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(30));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Helper processes can hold files for a moment after the browser exits.
        for _ in 0..40 {
            if std::fs::remove_dir_all(&self.profile).is_ok() || !self.profile.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn find_browser() -> Result<PathBuf, String> {
    if let Ok(path) = std::env::var("TABREEL_BROWSER") {
        let path = PathBuf::from(path);
        return if path.is_file() { Ok(path) } else { Err(format!("TABREEL_BROWSER points to {}, which is not a file.", path.display())) };
    }
    let mut places: Vec<PathBuf> = Vec::new();
    for root in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Ok(root) = std::env::var(root) {
            for app in [r"Google\Chrome\Application\chrome.exe", r"BraveSoftware\Brave-Browser\Application\brave.exe", r"Microsoft\Edge\Application\msedge.exe"] {
                places.push(PathBuf::from(&root).join(app));
            }
        }
    }
    for app in ["Google Chrome", "Brave Browser", "Microsoft Edge", "Chromium"] {
        places.push(format!("/Applications/{app}.app/Contents/MacOS/{app}").into());
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for app in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "brave-browser", "microsoft-edge"] {
                places.push(dir.join(app));
            }
        }
    }
    places.into_iter().find(|p| p.is_file()).ok_or_else(|| "Could not find Chrome, Brave or Edge. Set TABREEL_BROWSER to its full path.".into())
}

impl Chrome {
    pub fn launch(show_window: bool) -> Result<Self, String> {
        let browser = find_browser()?;
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let profile = std::env::temp_dir().join(format!("tabreel-{}-{unique}", std::process::id()));
        std::fs::create_dir(&profile).map_err(|e| format!("Could not make a browser profile: {e}"))?;
        let mut cmd = Command::new(&browser);
        cmd.arg(format!("--user-data-dir={}", profile.display()))
            .args(["--remote-debugging-port=0", "--no-first-run", "--no-default-browser-check", "--mute-audio"])
            .args(["--disable-background-networking", "--disable-sync", "--window-size=1280,900"]);
        if !show_window {
            cmd.arg("--headless=new");
        }
        let child = cmd.arg("about:blank").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        let child = match child {
            Ok(child) => child,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&profile);
                return Err(format!("Could not start {}: {e}", browser.display()));
            }
        };
        let mut process = Process { child, profile };

        let port_file = process.profile.join("DevToolsActivePort");
        let end = Instant::now() + CALL_TIMEOUT;
        let (port, path) = loop {
            if let Ok(text) = std::fs::read_to_string(&port_file) {
                let mut lines = text.lines();
                if let (Some(Ok(port)), Some(path)) = (lines.next().map(str::parse::<u16>), lines.next()) {
                    break (port, path.to_string());
                }
            }
            if let Ok(Some(status)) = process.child.try_wait() {
                return Err(format!("The browser closed while starting ({status})."));
            }
            if Instant::now() > end {
                return Err("The browser did not start in time.".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let ws = Socket::connect(port, &path).map_err(|e| format!("Could not connect to the browser: {e}"))?;

        let mut chrome = Chrome {
            ws, process, next_id: 0, session: String::new(), target: String::new(),
            known_tabs: vec![], status: None, loading: HashSet::new(), warnings: vec![],
        };
        // Pages must not be able to put files on this computer.
        chrome.browser_call("Browser.setDownloadBehavior", json!({"behavior": "deny"}))?;
        let tab = chrome.tabs()?.into_iter().next();
        let tab = match tab {
            Some(tab) => tab,
            None => chrome.browser_call("Target.createTarget", json!({"url": "about:blank"}))?["targetId"].as_str().unwrap_or_default().to_string(),
        };
        chrome.attach(tab)?;
        Ok(chrome)
    }

    fn tabs(&mut self) -> Result<Vec<String>, String> {
        let list = self.browser_call("Target.getTargets", json!({}))?;
        Ok(list["targetInfos"].as_array().into_iter().flatten()
            .filter(|t| t["type"] == "page")
            .filter_map(|t| t["targetId"].as_str().map(String::from)).collect())
    }

    fn attach(&mut self, tab: String) -> Result<(), String> {
        let reply = self.browser_call("Target.attachToTarget", json!({"targetId": tab, "flatten": true}))?;
        self.session = reply["sessionId"].as_str().ok_or("The browser refused to open a tab.")?.to_string();
        self.target = tab.clone();
        self.loading.clear();
        self.known_tabs.push(tab);
        for domain in ["Page", "Runtime", "Log", "Network"] {
            self.call(&format!("{domain}.enable"), json!({}))?;
        }
        self.call("Emulation.setDeviceMetricsOverride", json!({"width": 1280, "height": 800, "deviceScaleFactor": 1, "mobile": false}))?;
        self.call("Emulation.setScrollbarsHidden", json!({"hidden": true}))?;
        Ok(())
    }

    /// Moves to a tab the page opened, or to a remaining one if ours closed.
    pub fn follow_tabs(&mut self) -> Result<(), String> {
        let tabs = self.tabs()?;
        if let Some(new) = tabs.iter().rev().find(|t| !self.known_tabs.contains(t)).cloned() {
            self.known_tabs.extend(tabs);
            self.attach(new)?;
            self.warnings.push("The page opened a new tab; now on that tab.".into());
        } else if !tabs.contains(&self.target) {
            let last = tabs.last().cloned().ok_or("The last tab was closed.")?;
            self.attach(last)?;
            self.warnings.push("The tab closed; now on the previous tab.".into());
        }
        Ok(())
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let session = self.session.clone();
        self.request(method, params, Some(&session))
    }

    fn browser_call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.request(method, params, None)
    }

    fn send(&mut self, method: &str, params: Value, session: Option<&str>) -> Result<u64, String> {
        self.next_id += 1;
        let mut msg = json!({"id": self.next_id, "method": method, "params": params});
        if let Some(session) = session {
            msg["sessionId"] = json!(session);
        }
        self.ws.send(&msg.to_string()).map_err(|e| format!("Lost the browser: {e}"))?;
        Ok(self.next_id)
    }

    fn request(&mut self, method: &str, params: Value, session: Option<&str>) -> Result<Value, String> {
        let id = self.send(method, params, session)?;
        let end = Instant::now() + CALL_TIMEOUT;
        loop {
            match self.ws.read() {
                Ok(Some(text)) => {
                    let mut msg: Value = serde_json::from_str(&text).map_err(|e| format!("Bad reply from the browser: {e}"))?;
                    if msg["id"] == id {
                        return match msg.get("error") {
                            Some(e) => Err(e["message"].as_str().unwrap_or("The browser reported an error.").to_string()),
                            None => Ok(msg["result"].take()),
                        };
                    }
                    self.on_event(&msg)?;
                }
                Ok(None) => {}
                Err(e) => return Err(format!("Lost the browser: {e}")),
            }
            if Instant::now() > end {
                return Err(format!("The page did not answer within {} seconds ({method}).", CALL_TIMEOUT.as_secs()));
            }
        }
    }

    fn on_event(&mut self, msg: &Value) -> Result<(), String> {
        let p = &msg["params"];
        match msg["method"].as_str() {
            // An open dialog freezes the page, so it has to be answered right here.
            Some("Page.javascriptDialogOpening") => {
                let leaving = p["type"] == "beforeunload";
                let session = msg["sessionId"].as_str().map(String::from);
                self.send("Page.handleJavaScriptDialog", json!({"accept": leaving}), session.as_deref())?;
                if !leaving {
                    self.warn(format!("The page showed a {} saying \"{}\"; it was dismissed.", p["type"].as_str().unwrap_or("dialog"), p["message"].as_str().unwrap_or("")));
                }
            }
            Some("Runtime.exceptionThrown") => {
                let d = &p["exceptionDetails"];
                let text = d["exception"]["description"].as_str().or(d["text"].as_str()).unwrap_or("unknown");
                self.warn(format!("Page error: {}", text.lines().next().unwrap_or("")));
            }
            Some("Log.entryAdded") if p["entry"]["level"] == "error" => {
                self.warn(format!("Browser log: {}", p["entry"]["text"].as_str().unwrap_or("")));
            }
            Some("Network.requestWillBeSent") if matches!(p["type"].as_str(), Some("Document" | "Fetch" | "XHR" | "Script" | "Stylesheet")) => {
                // A new main page makes everything the old one was loading irrelevant.
                if p["type"] == "Document" && p["frameId"] == self.target.as_str() {
                    self.loading.clear();
                }
                self.loading.extend(p["requestId"].as_str().map(String::from));
            }
            Some("Network.loadingFinished" | "Network.loadingFailed") => {
                self.loading.remove(p["requestId"].as_str().unwrap_or_default());
            }
            Some("Network.responseReceived") if p["type"] == "Document" && p["frameId"] == self.target.as_str() => {
                self.status = p["response"]["status"].as_u64();
            }
            _ => {}
        }
        Ok(())
    }

    fn warn(&mut self, text: String) {
        let text: String = text.chars().take(300).collect();
        if self.warnings.len() < 8 && !self.warnings.contains(&text) {
            self.warnings.push(text);
        }
    }

    pub fn is_loading(&self) -> bool {
        !self.loading.is_empty()
    }

    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// Runs our helper in a separate world, so the page can neither see nor change it.
    pub fn eval(&mut self, expression: &str) -> Result<Value, String> {
        let mut last = String::new();
        for _ in 0..5 {
            let world = json!({"frameId": self.target, "worldName": "tabreel"});
            let result = self.call("Page.createIsolatedWorld", world).and_then(|w| {
                self.call("Runtime.evaluate", json!({
                    "expression": format!("{}\n{expression}", include_str!("agent.js")),
                    "contextId": w["executionContextId"], "returnByValue": true, "awaitPromise": true,
                }))
            });
            match result {
                Ok(mut r) => {
                    if let Some(e) = r.get("exceptionDetails") {
                        return Err(format!("Could not read the page: {}", e["exception"]["description"].as_str().unwrap_or("unknown error")));
                    }
                    return Ok(r["result"]["value"].take());
                }
                // The page moved on while we were asking. Ask the new one.
                Err(e) if e.contains("context") || e.contains("navigated") || e.contains("frame") => last = e,
                Err(e) => return Err(e),
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(last)
    }
}

impl Drop for Chrome {
    fn drop(&mut self) {
        // Ask politely first; Process then waits, and kills it if needed.
        let _ = self.send("Browser.close", json!({}), None);
        let _ = &self.process;
    }
}
