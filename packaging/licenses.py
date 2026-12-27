#!/usr/bin/env python3
"""Collects the license texts of all Rust packages in the finished program.
Author: RAVNUX. Writes assets/rust-packages-LICENSE.txt."""
import json, os, re, subprocess
SYSTEMS = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-gnu", "i686-pc-windows-gnu"]
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
packages, used = {}, set()
for T in SYSTEMS:
    meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", T], cwd=root))
    packages.update({(p["name"], "v" + p["version"]): p for p in meta["packages"]})
    tree = subprocess.check_output(["cargo", "tree", "--locked", "-p", "ravnux-mail", "--target", T, "-e", "normal", "--prefix", "none", "-f", "{p}"], cwd=root, text=True)
    used |= {tuple(l.split()[:2]) for l in tree.splitlines() if l.strip()}
texts, missing = {}, []
for p in sorted(packages.values(), key=lambda p: (p["name"], p["version"])):
    if (p["name"], "v" + p["version"]) not in used or p["name"].startswith("ravnux-mail"):
        continue
    d = os.path.dirname(p["manifest_path"])
    files = sorted(f for f in os.listdir(d) if re.match(r"(?i)(licen[cs]e|copying|notice|unlicense)", f) and os.path.isfile(os.path.join(d, f)))
    name = f'{p["name"]} {p["version"]} ({p["license"] or "see text"})'
    if not files:
        missing.append(name + (f', {p["repository"]}' if p["repository"] else ""))
    for f in files:
        t = open(os.path.join(d, f), encoding="utf-8", errors="replace").read().strip()
        texts.setdefault(re.sub(r"\s+", " ", t), (t, []))[1].append(name)
with open(os.path.join(root, "assets/rust-packages-LICENSE.txt"), "w") as o:
    o.write("RAVNUX Mail contains these Rust packages. Thanks to everyone behind them.\n")
    for t, names in texts.values():
        o.write("\n" + "=" * 78 + "\n" + "\n".join(dict.fromkeys(names)) + "\n" + "-" * 78 + "\n" + t + "\n")
    if missing:
        o.write("\n" + "=" * 78 + "\nPackages without a license file of their own, under the license named here:\n" + "\n".join(missing) + "\n")
print(len(texts), "texts,", len(missing), "without a file")
