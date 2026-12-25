"""Packs the released programs into one file that AI apps can install.

    python scripts/mcpb.py pack FILES VERSION        makes FILES/tabreel.mcpb
    python scripts/mcpb.py server MCPB VERSION       prints the MCP Registry entry for it
    python scripts/mcpb.py try MCPB VERSION          installs it in a temporary folder and uses it

FILES is a folder with the four files of a release. The .mcpb format:
https://github.com/modelcontextprotocol/mcpb/blob/main/MANIFEST.md
"""
import hashlib
import json
import os
import struct
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path

REPO = "https://github.com/Yassine-Messaoudi/tabreel"
ABOUT = "A real browser for AI agents that records every step as one shareable HTML replay."
PROGRAMS = {"win32": "server/tabreel.exe", "darwin": "server/tabreel-mac", "linux": "server/tabreel-linux"}


def universal(programs):
    """Joins Mac programs into one that runs on both kinds of Mac, as Apple's lipo does."""
    align = 14
    header = struct.pack(">II", 0xCAFEBABE, len(programs))
    offset, body = 1 << align, b""
    for program in programs:
        magic, cpu, kind = struct.unpack("<III", program[:12])
        assert magic == 0xFEEDFACF, "not a 64-bit Mac program"
        header += struct.pack(">IIIII", cpu, kind, offset, len(program), align)
        padded = program + b"\0" * (-len(program) % (1 << align))
        body += padded
        offset += len(padded)
    return header.ljust(1 << align, b"\0") + body


def ask(command, requests):
    """Sends MCP requests to the program and returns the results."""
    lines = "".join(json.dumps({"jsonrpc": "2.0", "id": i, **r}) + "\n" for i, r in enumerate(requests))
    done = subprocess.run(command, input=lines.encode(), stdout=subprocess.PIPE, timeout=90, check=True)
    answers = [json.loads(line) for line in done.stdout.decode().splitlines()]
    assert [a["id"] for a in answers] == list(range(len(requests))), answers
    return [a["result"] for a in answers]


def here():
    return sys.platform if sys.platform in PROGRAMS else "linux"


def pack(files, version):
    def from_tar(name):
        with tarfile.open(files / f"tabreel-{name}.tar.gz") as tar:
            return tar.extractfile("tabreel").read()

    with zipfile.ZipFile(files / "tabreel-windows-x64.zip") as windows:
        programs = {"win32": windows.read("tabreel.exe"), "linux": from_tar("linux-x64"),
                    "darwin": universal([from_tar("mac-intel"), from_tar("mac-apple-silicon")])}
        texts = {name: windows.read(name) for name in ("README.md", "LICENSE")}
    with tempfile.TemporaryDirectory() as folder:
        program = Path(folder, Path(PROGRAMS[here()]).name)
        program.write_bytes(programs[here()])
        program.chmod(0o755)
        hello, tools = ask([program, "mcp"], [{"method": "initialize", "params": {}}, {"method": "tools/list"}])
    assert hello["serverInfo"]["version"] == version, hello
    command = lambda system: {"command": "${__dirname}/" + PROGRAMS[system]}
    manifest = {
        "manifest_version": "0.3",
        "name": "tabreel",
        "display_name": "tabreel",
        "version": version,
        "description": ABOUT,
        "long_description": "Gives your AI a real browser and records everything it does into one HTML file. Open it to see where the AI "
                            "clicked, what it was sent, and where it failed. Needs Chrome, Brave or Edge. Replays are saved in "
                            "`tabreel-replays` in your home folder.",
        "author": {"name": "Yassine Messaoudi", "url": "https://github.com/Yassine-Messaoudi"},
        "repository": {"type": "git", "url": REPO + ".git"},
        "homepage": REPO,
        "support": REPO + "/issues",
        "license": "MIT",
        "keywords": ["browser", "replay", "agent"],
        "server": {
            "type": "binary",
            "entry_point": PROGRAMS["darwin"],
            "mcp_config": {**command("darwin"), "args": ["mcp"], "env": {},
                           "platform_overrides": {s: command(s) for s in ("win32", "linux")}},
        },
        "tools": [{"name": t["name"], "description": t["description"]} for t in tools["tools"]],
        "compatibility": {"platforms": ["darwin", "win32", "linux"]},
    }
    contents = {"manifest.json": json.dumps(manifest, indent=2).encode(), **texts,
                **{PROGRAMS[s]: data for s, data in programs.items()}}
    out = files / "tabreel.mcpb"
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as package:
        for name, data in contents.items():
            # A fixed date, so packing the same files again gives the same package.
            entry = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
            entry.create_system = 3
            entry.external_attr = (0o100755 if name.startswith("server/") else 0o100644) << 16
            entry.compress_type = zipfile.ZIP_DEFLATED
            package.writestr(entry, data)
    print(out, out.stat().st_size)


def server(package, version):
    print(json.dumps({
        "$schema": "https://static.modelcontextprotocol.io/schemas/2025-12-11/server.schema.json",
        "name": "io.github.Yassine-Messaoudi/tabreel",
        "title": "tabreel",
        "description": ABOUT,
        "repository": {"url": REPO, "source": "github"},
        "version": version,
        "packages": [{
            "registryType": "mcpb",
            "identifier": f"{REPO}/releases/download/v{version}/tabreel.mcpb",
            "fileSha256": hashlib.sha256(package.read_bytes()).hexdigest(),
            "transport": {"type": "stdio"},
        }],
    }, indent=2))


def attempt(package, version):
    with tempfile.TemporaryDirectory() as folder:
        with zipfile.ZipFile(package) as files:
            for entry in files.infolist():
                os.chmod(files.extract(entry, folder), entry.external_attr >> 16)
        manifest = json.loads(Path(folder, "manifest.json").read_text())
        config = manifest["server"]["mcp_config"]
        config.update(config["platform_overrides"].get(here(), {}))
        command = [part.replace("${__dirname}", folder) for part in (config["command"], *config["args"])]
        hello, tools, page, clip = ask(command + ["--replays", str(Path(folder, "replays"))], [
            {"method": "initialize", "params": {}},
            {"method": "tools/list"},
            {"method": "tools/call", "params": {"name": "open", "arguments": {"url": "https://example.com"}}},
            {"method": "tools/call", "params": {"name": "clip", "arguments": {}}},
        ])
        assert hello["serverInfo"]["version"] == manifest["version"] == version, hello
        assert [t["name"] for t in tools["tools"]] == [t["name"] for t in manifest["tools"]]
        assert not page["isError"] and "Learn more" in page["content"][0]["text"], page
        assert not clip["isError"] and len(list(Path(folder, "replays").iterdir())) == 2, clip
    print(f"tabreel.mcpb {version} works on {here()}")


if __name__ == "__main__":
    {"pack": pack, "server": server, "try": attempt}[sys.argv[1]](Path(sys.argv[2]), sys.argv[3])
