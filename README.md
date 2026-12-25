# tabreel

**A browser for AI agents, with instant replay.**

Your agent says it finished the job. Did it? tabreel gives an AI a real browser, and records everything it does into one HTML file. Open the file and watch each step: where it clicked, what it saw, and where it went wrong.

![A tabreel clip](demo/replay.gif)

This clip was made with `tabreel clip`. The full replay is in [demo/wikipedia.html](demo/wikipedia.html). Download it and open it in any browser.

- **One-file replays.** Pictures, steps, errors, the page text and exactly what the AI was sent. Works offline, with nothing to install for the person watching.
- **Clips to post.** Turn a replay, or only the steps that matter, into a GIF.
- **Clean pages.** The AI gets short text with a ref for everything it can use, such as `[e12 button "Save"]`, instead of page code. Parts it was already sent are not repeated.
- **Clear failures.** "Save is covered by a cookie banner" instead of a click that silently does nothing.
- **Real browser.** Uses the Chrome, Brave or Edge you already have, with a separate empty profile that is deleted afterwards.
- **Small.** One program, written in Rust, with two direct dependencies.

## Install

You need Chrome, Brave or Edge. You do not need Rust.

**Windows** (PowerShell)

```powershell
irm https://github.com/Yassine-Messaoudi/tabreel/releases/latest/download/tabreel-windows-x64.zip -OutFile "$env:TEMP\tabreel.zip"
Expand-Archive "$env:TEMP\tabreel.zip" "$HOME\tabreel" -Force
```

The program is now `tabreel.exe` in the `tabreel` folder in your home folder.

**Mac** (use `mac-intel` instead of `mac-apple-silicon` on an older Intel Mac)

```sh
mkdir -p ~/.local/bin
curl -fsSL https://github.com/Yassine-Messaoudi/tabreel/releases/latest/download/tabreel-mac-apple-silicon.tar.gz | tar -xz -C ~/.local/bin tabreel
```

**Linux** (x64)

```sh
mkdir -p ~/.local/bin
curl -fsSL https://github.com/Yassine-Messaoudi/tabreel/releases/latest/download/tabreel-linux-x64.tar.gz | tar -xz -C ~/.local/bin tabreel
```

You can also get the files, with checksums, from the [releases page](https://github.com/Yassine-Messaoudi/tabreel/releases/latest). They are not code-signed yet, so Windows or macOS may warn you if you download them with a browser.

**With Rust**

```sh
cargo install --locked --git https://github.com/Yassine-Messaoudi/tabreel
```

## Connect it to your AI

tabreel speaks [MCP](https://modelcontextprotocol.io). For Claude Code on Windows:

```powershell
claude mcp add --scope user tabreel -- "$HOME\tabreel\tabreel.exe" mcp
```

On Mac and Linux:

```sh
claude mcp add --scope user tabreel -- ~/.local/bin/tabreel mcp
```

For other apps, add a server with the full path of the program as the command, and `mcp` as the argument. Then ask for something like *"Use tabreel to find the newest Rust release, then give me the replay."*

Replays are saved in `tabreel-replays` in your home folder.

## Use it without an AI

If your terminal cannot find `tabreel`, use its full path.

```sh
tabreel read https://news.ycombinator.com   # print a page the way an agent sees it
tabreel run examples/wikipedia.txt          # run a script of steps
tabreel run steps.txt --show                # the same, with the window visible
```

A script has one step per line, and stops with an error code at the first failure:

```text
open example.com
type Email => me@example.com
click Sign in
expect Welcome
```

## Make a clip

Ask your AI for a clip, or make one from any replay file:

```sh
tabreel clip replay.html                          # saves replay.gif next to it
tabreel clip replay.html --steps 2-5              # only these steps
tabreel clip replay.html --out clip.gif           # choose the file name
```

Replays and clips say "Made with tabreel". Use `--no-credit` to leave that out: after `mcp` or `run` for replays, and after `clip` for clips.

## How much smaller are the pages?

Characters of page code compared with the full tabreel text, measured on 25 December 2026:

| Page | Page code | tabreel |
|---|---:|---:|
| Hacker News front page | 32,477 | 7,462 |
| rust-lang.org | 18,272 | 4,304 |
| GitHub, servo/servo | 467,062 | 15,020 |
| Wikipedia, Rust article | 1,409,806 | 114,575 |

Long pages are sent 8,000 characters at a time, and only what changed is sent again.

## Before you share a replay or clip

It shows what was on the screen. Text typed into password, card and one-time-code fields is hidden, but names, emails, page addresses and anything else on the page are not. Look through it before you send it to someone.

## What it does not do yet

- Read or click inside embedded frames
- Upload or download files
- Use your existing logins
- Get around CAPTCHAs or bot checks. That is on purpose.

## Development

```sh
cargo test    # needs Chrome, Brave or Edge
```

The tests drive a real browser against a small local site.

## License

[MIT](LICENSE)
