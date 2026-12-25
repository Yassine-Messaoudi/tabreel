mod chrome;
mod clip;
mod mcp;
mod replay;
mod session;
mod ws;

use serde_json::{json, Value};
use session::Session;
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = "tabreel - a browser for AI agents that records what they do

  tabreel mcp            Connect to an AI app over MCP
  tabreel read URL       Print a page the way an agent sees it
  tabreel run FILE       Run a script of steps, one per line
  tabreel clip REPLAY    Turn a replay file into a GIF to share

Options:
  --show                 Show the browser window
  --replays DIR          Where replays go (default: tabreel-replays in your home folder)
  --no-credit            Leave out the \"Made with tabreel\" mark
  --steps 2-5            For clip: only these steps
  --out FILE.gif         For clip: where to save it (default: next to the replay)

Script steps:
  open example.com
  click Sign in
  type Email => me@example.com
  press Enter
  scroll down
  back
  expect Welcome
  note Why I am doing this
";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let (mut show, mut replays, mut words) = (false, None, Vec::new());
    let (mut credit, mut out, mut steps) = (true, None, None);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--show" => show = true,
            "--replays" => replays = Some(PathBuf::from(args.next().ok_or("--replays needs a folder.")?)),
            "--no-credit" => credit = false,
            "--out" => out = Some(PathBuf::from(args.next().ok_or("--out needs a file name.")?)),
            "--steps" => {
                let text = args.next().unwrap_or_default();
                let (from, to) = text.split_once('-').unwrap_or((&text, &text));
                let number = |n: &str| n.trim().parse::<usize>().map_err(|_| "Write --steps as 2-5.");
                steps = Some((number(from)?, number(to)?));
            }
            "--help" | "-h" => words.insert(0, "help".to_string()),
            "--version" | "-V" => {
                println!("tabreel {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            _ if a.starts_with("--") => return Err(format!("Unknown option {a}.\n\n{HELP}")),
            _ => words.push(a),
        }
    }
    let replays = match replays {
        Some(dir) => dir,
        None => std::env::home_dir().ok_or("Could not find your home folder. Use --replays DIR.")?.join("tabreel-replays"),
    };
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        ["mcp"] => mcp::serve(show, &replays, credit),
        ["read", url] => {
            let mut s = Session::start(show, &replays, credit)?;
            s.act("open", &json!({"url": url}))?;
            println!("{}", s.text);
            eprintln!("\nPage code: {} characters. Agent view: {} characters.\nReplay: {}", s.html_size, s.text.chars().count(), s.replay_path().display());
            Ok(())
        }
        ["run", file] => {
            let script = std::fs::read_to_string(file).map_err(|e| format!("Could not read {file}: {e}"))?;
            let steps = parse(&script)?;
            let mut s = Session::start(show, &replays, credit)?;
            let mut result = Ok(());
            for (line, action, args) in steps {
                match s.act(&action, &args) {
                    Ok(_) => println!("ok    {line}"),
                    Err(e) => {
                        println!("FAIL  {line}");
                        result = Err(e.split("\n\n").next().unwrap_or_default().to_string());
                        break;
                    }
                }
            }
            println!("Replay: {}", s.replay_path().display());
            result
        }
        ["clip", replay] => {
            let replay = PathBuf::from(replay);
            let out = out.unwrap_or_else(|| replay.with_extension("gif"));
            // Never write over the replay itself, or anything else that is not a clip.
            if !out.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif")) {
                return Err("The clip's file name must end in .gif.".into());
            }
            clip::make(&replay, &out, steps, credit)?;
            println!("Clip: {}\nLook at it before you share it: it shows what was on the screen.", out.display());
            Ok(())
        }
        ["help", ..] | [] => {
            print!("{HELP}");
            Ok(())
        }
        _ => Err(format!("I did not understand that.\n\n{HELP}")),
    }
}

fn parse(script: &str) -> Result<Vec<(String, String, Value)>, String> {
    let mut steps = Vec::new();
    for (i, line) in script.lines().enumerate() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (action, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = rest.trim();
        let args = match action {
            "back" | "snapshot" => json!({}),
            _ if rest.is_empty() => return Err(format!("Line {}: \"{action}\" needs something after it.", i + 1)),
            "open" => json!({"url": rest}),
            "click" => json!({"target": rest}),
            "press" => json!({"key": rest}),
            "scroll" => json!({"direction": rest}),
            "expect" | "note" => json!({"text": rest}),
            "type" => {
                let (target, text) = rest.split_once("=>").ok_or(format!("Line {}: write it as: type Field => text", i + 1))?;
                json!({"target": target.trim(), "text": text.trim()})
            }
            _ => return Err(format!("Line {}: unknown step \"{action}\".", i + 1)),
        };
        steps.push((line.to_string(), action.to_string(), args));
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_read() {
        let steps = parse("# hi\n\nopen a.com\ntype Email => a => b\nback").unwrap();
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[1].2, json!({"target": "Email", "text": "a => b"}));
        assert!(parse("click").unwrap_err().contains("Line 1"));
        assert!(parse("open a\nfly away").unwrap_err().contains("Line 2"));
    }
}
