#!/usr/bin/env python3
"""Writes THIRD-PARTY.txt: every component inside outsave.exe with its license text.
Run from the project folder after changing dependencies: python packaging/licenses.py"""
import json, pathlib, subprocess

TARGET = "x86_64-pc-windows-msvc"
root = pathlib.Path(__file__).resolve().parent.parent


def cargo(*a):
    return subprocess.run(["cargo", *a], cwd=root, check=True, capture_output=True, text=True, encoding="utf-8").stdout


tree = cargo("tree", "--locked", "--target", TARGET, "-e", "normal", "--prefix", "none", "-f", "{p}")
used = {tuple(l.split()[:2]) for l in tree.splitlines() if l.strip()}
packages = [p for p in json.loads(cargo("metadata", "--locked", "--format-version", "1"))["packages"]
            if (p["name"], "v" + p["version"]) in used and p["name"] != "outsave"]
packages.sort(key=lambda p: (p["name"], p["version"]))

out = ["OutSave is free software under the GNU General Public License v3.0 or later (see LICENSE).",
       "It contains the components below, each under its own license.",
       "Components without a text of their own further down use the standard text of the named license, also printed here.", ""]
texts = {}
for p in packages:
    out.append(f"{p['name']} {p['version']} - {p['license']} - {p['repository'] or 'https://crates.io/crates/' + p['name']}")
    folder = pathlib.Path(p["manifest_path"]).parent
    for f in sorted(folder.iterdir()):
        if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")):
            t = "\n".join(l.rstrip() for l in f.read_text("utf-8", "replace").strip().splitlines())
            texts.setdefault(t, []).append(p["name"])
out += ["Onest font - OFL-1.1 - https://github.com/googlefonts/onest",
        "Phosphor Icons font - MIT, Copyright (c) 2023 Phosphor Icons - https://github.com/phosphor-icons/web",
        "Rust standard library - MIT OR Apache-2.0 - https://github.com/rust-lang/rust",
        "Installer: Inno Setup - https://jrsoftware.org/isinfo.php", ""]
texts.setdefault((root / "assets/onest-OFL.txt").read_text("utf-8").strip(), []).append("Onest font")
for t, names in sorted(texts.items(), key=lambda x: x[1][0].lower()):
    out += ["=" * 80, ", ".join(sorted(set(names))), "=" * 80, "", t, ""]
(root / "THIRD-PARTY.txt").write_text("\n".join(out), "utf-8", newline="\n")
print(len(packages), "crates,", len(texts), "license texts")
