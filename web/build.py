#!/usr/bin/env python3
"""Builds the browser version: one HTML file with the engine inside, which needs no server.

usage: web/build.py [output]   (default target/web/index.html)

Needs the WebAssembly target once: rustup target add wasm32-wasip1
"""
import base64
import gzip
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "wasm32-wasip1"


def replace(text, old, new):
    assert text.count(old) == 1, f"ui/index.html must contain {old!r} once"
    return text.replace(old, new)


def main():
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "target/web/index.html"
    # Panic messages name source files. Keep the home folder out of those of the dependencies. Cargo
    # adds these flags to the ones in .cargo/config.toml.
    cargo_home = os.environ.get("CARGO_HOME") or Path.home() / ".cargo"
    flags = json.dumps([f"--remap-path-prefix={cargo_home}=/cargo"])
    subprocess.run(
        ["cargo", "rustc", "--config", f"target.{TARGET}.rustflags={flags}",
         "--lib", "--release", "--target", TARGET, "--crate-type", "cdylib"],
        cwd=ROOT, check=True,
    )
    wasm = (ROOT / "target" / TARGET / "release/bughouse_uci.wasm").read_bytes()
    packed = base64.b64encode(gzip.compress(wasm, 9, mtime=0)).decode()
    page = (ROOT / "ui/index.html").read_text()
    css = (ROOT / "ui/pieces.css").read_text()
    script = (ROOT / "web/backend.js").read_text()
    page = replace(page, '<link rel="stylesheet" href="/pieces.css">', f"<style>\n{css}</style>")
    page = replace(page, "<!-- web/build.py puts the engine here -->",
                   f'<script>\nconst WASM_GZIP_BASE64 = "{packed}";\n{script}</script>')
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(page)
    print(f"{out}: {len(page) // 1024} KB")


if __name__ == "__main__":
    main()
