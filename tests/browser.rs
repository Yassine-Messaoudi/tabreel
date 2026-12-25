//! Drives the real program against a real browser and a tiny local site.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};

const HOME: &str = r#"<title>Shop</title><h1>Shop</h1><p>Hello <b>there</b></p><p style="display:none">SECRETLY HIDDEN</p>
<a href="/next">Next page</a> <a href="/icon"><i></i></a> <a href="/n">Issues <b>7</b> (7)</a> <button><i class="icon icon-copy"></i></button> <label><input type="checkbox">I agree to the <a href="/terms">terms</a></label> <a href="/next" target="_blank">New tab</a>
<form action="/done"><label>Name <input name="name"></label><label>Password <input type="password" name="p"></label>
<select aria-label="Size"><option>Small</option><option>Large</option></select><input type="date" aria-label="Day">
<button type="button" onclick="document.title='saved';out.textContent='Saved '+document.querySelector('[name=name]').value">Save</button><button>Send</button></form>
<button>Twin</button><button>Twin</button><button disabled>Off</button>
<button onclick="out.textContent='Answer '+confirm('Sure?')">Ask</button>
<button onclick="setTimeout(()=>out.textContent='Late news',900)">Slow</button>
<button onclick="throw new Error('kaboom')">Break</button>
<div style="position:relative;width:200px;height:40px"><button>Buried</button><div id="cover" style="position:absolute;inset:0;background:#ccc">Banner</div></div>
<button onclick="history.pushState(0,'','#data');fetch('/data').then(r=>r.text()).then(t=>out.textContent=t)">Load</button>
<time datetime="2026-12-10T13:15:33Z">2 weeks ago</time> <my-el></my-el><a href="/next" style="font-size:10px"><img alt="Badge" width="90" height="60" src="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='90' height='60'/%3E"></a><p id="out"></p>
<script>customElements.define('my-el',class extends HTMLElement{connectedCallback(){this.attachShadow({mode:'open'}).innerHTML='<button onclick="document.getElementById(`out`).textContent=`From shadow`">Shadow</button>'}});
globalThis.__tr={snapshot:()=>({text:'FAKE'})}</script>"#;

const LONG: &str = concat!("<title>Long</title><p id=p></p><p>THE END</p>", "<script>p.textContent='word '.repeat(4000)</script>");

fn site() -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in server.incoming().flatten() {
            std::thread::spawn(move || {
                let mut stream = stream;
                let mut line = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let _ = reader.read_line(&mut line);
                let mut header = String::new();
                while reader.read_line(&mut header).is_ok_and(|n| n > 2) {
                    header.clear();
                }
                let path = line.split(' ').nth(1).unwrap_or("/");
                let (status, body) = match path.split('?').next().unwrap() {
                    "/" => ("200 OK", HOME),
                    "/next" => ("200 OK", "<title>Next</title><h2>Second page</h2>"),
                    "/data" => {
                        std::thread::sleep(std::time::Duration::from_millis(1200));
                        ("200 OK", "Fresh data")
                    }
                    "/long" => ("200 OK", LONG),
                    "/done" => ("200 OK", "<title>Done</title>Form sent"),
                    _ => ("404 Not Found", "<title>Missing</title>Nothing here"),
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    address
}

struct Agent {
    child: Child,
    out: BufReader<ChildStdout>,
    id: u64,
    dir: PathBuf,
}

impl Agent {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("tabreel-test-{name}-{}", std::process::id()));
        let mut child = Command::new(env!("CARGO_BIN_EXE_tabreel")).arg("mcp").arg("--replays").arg(&dir)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        Agent { child, out, id: 0, dir }
    }
    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params});
        writeln!(self.child.stdin.as_mut().unwrap(), "{msg}").unwrap();
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], self.id);
        reply
    }
    fn tool(&mut self, name: &str, args: Value) -> (bool, String) {
        let r = self.ask("tools/call", json!({"name": name, "arguments": args}));
        (r["result"]["isError"] == false, r["result"]["content"][0]["text"].as_str().unwrap().to_string())
    }
    #[track_caller]
    fn good(&mut self, name: &str, args: Value, want: &str) -> String {
        let (ok, text) = self.tool(name, args);
        assert!(ok && text.contains(want), "wanted {want:?}, got: {text}");
        text
    }
    #[track_caller]
    fn bad(&mut self, name: &str, args: Value, want: &str) {
        let (ok, text) = self.tool(name, args);
        assert!(!ok && text.contains(want), "wanted failure {want:?}, got: {text}");
    }
    /// Closes the program the way an AI app does, and returns the replay's data and file text.
    fn finish(mut self) -> (Value, String) {
        drop(self.child.stdin.take());
        assert!(self.child.wait().unwrap().success());
        let mut rest = String::new();
        self.out.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "");
        let file = std::fs::read_dir(&self.dir).unwrap().next().unwrap().unwrap().path();
        let html = std::fs::read_to_string(file).unwrap();
        std::fs::remove_dir_all(&self.dir).unwrap();
        let data = html.split_once(r#"type="application/json">"#).unwrap().1.split_once("</script>").unwrap().0;
        (serde_json::from_str(data).unwrap(), html)
    }
}

#[test]
fn speaks_mcp() {
    let mut a = Agent::new("mcp");
    assert_eq!(a.ask("initialize", json!({"protocolVersion": "2025-06-18"}))["result"]["serverInfo"]["name"], "tabreel");
    writeln!(a.child.stdin.as_mut().unwrap(), r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#).unwrap();
    assert_eq!(a.ask("tools/list", json!({}))["result"]["tools"].as_array().unwrap().len(), 11);
    assert_eq!(a.ask("nope", json!({}))["error"]["code"], -32601);
    assert_eq!(a.ask("tools/call", json!({"name": "nope"}))["error"]["code"], -32602);
    a.bad("replay", json!({}), "Nothing has been recorded");
    a.bad("open", json!({"url": "file:///C:/Windows/win.ini"}), "Only http and https");
    a.finish();
}

#[test]
fn reads_and_fills_pages() {
    let url = site();
    let mut a = Agent::new("fill");
    let page = a.good("open", json!({"url": url}), "# Shop");
    assert!(page.contains("Hello there") && page.contains("link \"Next page\"]") && page.contains("button \"Off\" disabled"), "{page}");
    assert!(page.contains("link \"to /icon\"]") && page.contains("checkbox \"I agree to the terms\"] [") && page.matches("Password").count() == 1, "{page}");
    assert!(!page.contains("SECRETLY") && !page.contains("FAKE"), "{page}");
    assert!(page.contains("link \"Issues 7\"]") && page.contains("button \"copy icon\"]"), "{page}");
    assert!(page.contains("2 weeks ago (2026-12-10T13:15:33Z)"), "{page}");
    // The click must not return before the data it asked for has arrived.
    a.good("click", json!({"target": "Load"}), "Fresh data");
    let name = page.split('[').find(|p| p.contains("textbox \"Name\"")).unwrap().split(' ').next().unwrap().to_string();
    a.good("type", json!({"target": name, "text": "Ann"}), "value=\"Ann\"");
    a.good("type", json!({"target": name, "text": "Bo"}), "value=\"Bo\"");
    a.good("type", json!({"target": "Password", "text": "hunter2-xyz"}), "(filled, hidden)");
    a.good("type", json!({"target": "Size", "text": "Large"}), "value=\"Large\"");
    a.bad("type", json!({"target": "Size", "text": "Huge"}), "No option");
    a.good("type", json!({"target": "Day", "text": "2026-12-25"}), "value=\"2026-12-25\"");
    a.good("click", json!({"target": "Save"}), "Saved Bo");
    a.good("type", json!({"target": name, "text": ""}), "textbox \"Name\"]");
    a.good("click", json!({"target": "Shadow"}), "From shadow");
    let (data, html) = a.finish();
    assert!(!html.contains("hunter2-xyz"), "password leaked into the replay");
    let steps = data["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 11);
    assert!(steps[1]["before"].is_string() && steps[1]["after"].is_string() && steps[1]["target"].is_array());
    assert_eq!(steps[6]["error"].as_str().unwrap().split('.').next().unwrap(), "No option \"Huge\"");
}

#[test]
fn replay_shows_exactly_what_the_agent_was_sent() {
    let url = site();
    let mut a = Agent::new("sent");
    let sent = [
        a.good("open", json!({"url": format!("{url}/long")}), "Stopped at character"),
        a.good("note", json!({"text": "Look"}), "Noted."),
        a.good("open", json!({"url": url}), "# Shop"),
        a.good("click", json!({"target": "Slow"}), "lines as before"),
        a.tool("click", json!({"target": "Unicorn"})).1,
    ];
    let (data, _) = a.finish();
    let steps = data["steps"].as_array().unwrap();
    assert_eq!(steps.iter().map(|s| s["sent"].as_str().unwrap()).collect::<Vec<_>>(), sent);
    // The rest of a long page is still in the replay, but not as something the agent was sent.
    assert!(steps[0]["saw"].as_str().unwrap().contains("THE END") && !sent[0].contains("THE END"));
}

#[test]
fn makes_clips() {
    let url = site();
    let mut a = Agent::new("clip");
    a.bad("clip", json!({}), "Nothing has been recorded");
    a.good("note", json!({"text": "Look at the shop"}), "Noted.");
    a.good("open", json!({"url": url}), "# Shop");
    a.good("click", json!({"target": "Save"}), "Saved");
    a.bad("click", json!({"target": "Unicorn"}), "is called");
    a.bad("clip", json!({"from": 2}), "both");
    a.bad("clip", json!({"from": 2, "to": 9}), "only steps 1 to 4");
    let path = a.good("clip", json!({}), "Clip: ").replace("Clip: ", "");
    let frames = |path: &str| {
        let mut gif = gif::DecodeOptions::new().read_info(std::fs::File::open(path).unwrap()).unwrap();
        assert_eq!((gif.width(), gif.height()), (960, 692));
        let mut delays = vec![];
        while let Some(f) = gif.read_next_frame().unwrap() {
            delays.push(u32::from(f.delay));
        }
        delays
    };
    let all = frames(&path);
    // A note, a page, six frames of moving, the aim, the result and the failure.
    assert_eq!(all.len(), 11, "{all:?}");
    assert!((700..2000).contains(&all.iter().sum::<u32>()), "{all:?}");
    a.good("clip", json!({"from": 1, "to": 2}), "Clip: ");
    assert_eq!(frames(&path).len(), 2);
    std::fs::remove_file(&path).unwrap();
    a.finish();
}

#[test]
fn moves_between_pages() {
    let url = site();
    let mut a = Agent::new("move");
    a.good("open", json!({"url": url}), "# Shop");
    a.good("click", json!({"target": "Next page"}), "## Second page");
    a.good("back", json!({}), "# Shop");
    a.good("click", json!({"target": "Badge"}), "## Second page");
    a.good("back", json!({}), "# Shop");
    a.good("type", json!({"target": "Name", "text": "Ann", "submit": true}), "Form sent");
    a.good("open", json!({"url": format!("{url}/lost")}), "error 404");
    a.good("open", json!({"url": url}), "# Shop");
    a.good("click", json!({"target": "New tab"}), "now on that tab");
    a.good("expect", json!({"text": "second PAGE"}), "Second page");
    a.bad("open", json!({"url": "http://127.0.0.1:1"}), "Could not open");
    let (data, _) = a.finish();
    // The highlight covers the image, not the thin line of text around it.
    let badge = &data["steps"][3];
    assert_eq!((badge["target"][2].as_f64(), badge["target"][3].as_f64()), (Some(90.0), Some(60.0)), "{}", badge["target"]);
}

#[test]
fn explains_what_went_wrong() {
    let url = site();
    let mut a = Agent::new("wrong");
    a.good("open", json!({"url": url}), "# Shop");
    a.bad("click", json!({"target": "Buried"}), "covered by div#cover \"Banner\"");
    a.bad("click", json!({"target": "Twin"}), "matches 2 things");
    a.bad("click", json!({"target": "Off"}), "disabled");
    a.bad("click", json!({"target": "e999"}), "not on the page");
    a.bad("click", json!({"target": "Unicorn"}), "is called \"Unicorn\"");
    a.good("click", json!({"target": "Ask"}), "Answer false");
    a.good("click", json!({"target": "Break"}), "kaboom");
    let slow = a.good("click", json!({"target": "Slow"}), "lines as before");
    assert!(!slow.contains("Hello there"), "{slow}");
    a.good("snapshot", json!({}), "Hello there");
    a.good("expect", json!({"text": "Late news"}), "Late news");
    a.bad("expect", json!({"text": "Never"}), "does not show");
    a.good("note", json!({"text": "</script><b>hi"}), "Noted.");
    let (data, _) = a.finish();
    let steps = data["steps"].as_array().unwrap();
    assert_eq!(steps.iter().filter(|s| s["error"].is_string()).count(), 6);
    assert_eq!(steps[12]["detail"], "</script><b>hi");
}
