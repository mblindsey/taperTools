#!/usr/bin/env python3
"""Fail if Cargo.toml's rust-version is older than a dependency needs.

`[workspace.package] rust-version` tells people building from source which
Rust they need. Dependencies raise their own minimum over time, so compare
it with the highest `rust-version` any package in Cargo.lock declares.

Usage: python3 ci/check-rust-version.py   (from the repository root)
"""
import json
import subprocess
import sys
import tomllib


def key(v):
    return tuple(int(x) for x in (v.split(".") + ["0", "0"])[:3])


meta = json.loads(
    subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
)
# The vendored alac-encoder keeps its own (lower) rust-version: it has no
# dependencies, and the workspace's value is the one that matters to people
# building TaperBench.
with open("Cargo.toml", "rb") as f:
    declared = tomllib.load(f)["workspace"]["package"]["rust-version"]
ours = set(meta["workspace_members"])
deps = [(p["rust_version"], p["name"]) for p in meta["packages"] if p["id"] not in ours and p.get("rust_version")]
need, who = max(deps, key=lambda d: key(d[0]))
if key(declared) < key(need):
    print(f"::error file=Cargo.toml::rust-version is {declared}, but {who} needs Rust {need}. Raise it in [workspace.package].")
    sys.exit(1)
print(f"rust-version covers every dependency (highest: {who} needs {need})")
