# tabreel

**A browser for AI agents, with instant replay.**

Your agent says it finished the job. Did it? tabreel gives an AI a real browser, and records everything it does into one HTML file. Open the file and watch each step: where it clicked, what it saw, and where it went wrong.

![A tabreel replay](demo/replay.gif)

The recording above is in [demo/wikipedia.html](demo/wikipedia.html). Download it and open it in any browser.

- **One-file replays.** Pictures, steps, errors and the exact text the AI saw. Works offline, with nothing to install for the person watching.
- **Clean pages.** The AI gets short text with a ref for everything it can use, such as `[e12 button "Save"]`, instead of page code.
- **Clear failures.** "Save is covered by a cookie banner" instead of a click that silently does nothing.
- **Real browser.** Uses the Chrome, Brave or Edge you already have, with a separate empty profile that is deleted afterwards.
- **Small.** One program, written in Rust, with one direct dependency.

## Install

You need [Rust](https://rustup.rs) and Chrome, Brave or Edge.

```sh
cargo install --locked --git https://github.com/Yassine-Messaoudi/tabreel
```

## Connect it to your AI

tabreel speaks [MCP](https://modelcontextprotocol.io). For Claude Code:

```sh
claude mcp add tabreel -- tabreel mcp
```

For other apps, add a server with the command `tabreel` and the argument `mcp`. Then ask for something like *"Use tabreel to find the newest Rust release, then give me the replay."*

Replays are saved in `tabreel-replays` in your home folder.

## Use it without an AI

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

## How much smaller are the pages?

Characters of page code compared with the full tabreel text, measured on 25 December 2026:

| Page | Page code | tabreel |
|---|---:|---:|
| Hacker News front page | 32,833 | 7,507 |
| rust-lang.org | 18,272 | 4,304 |
| GitHub, servo/servo | 466,958 | 13,911 |
| Wikipedia, Rust article | 1,409,806 | 114,696 |

Long pages are sent 12,000 characters at a time.

## Before you share a replay

A replay shows what was on the screen. Text typed into password, card and one-time-code fields is hidden, but names, emails, page addresses and anything else on the page are not. Look through a replay before you send it to someone.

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
