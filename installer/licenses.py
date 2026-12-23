"""Prints the license notices of everything compiled into the program. usage: licenses.py <target triple>"""
import json
import subprocess
import sys
from pathlib import Path

root = Path(__file__).parent.parent
meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", sys.argv[1]], cwd=root))
print("Checalisto es software libre con licencia GPL-3.0, sin garantía y sin soporte.\nCódigo: https://github.com/psyrax/checalisto\nHecho con Slint: https://slint.dev\n")
print((root / "LICENSE").read_text())
print("Componentes de terceros:\n")
print((root / "crates/app/assets/fonts/LICENSE-SourceSans3.txt").read_text())
seen = {}
for p in sorted(meta["packages"], key=lambda p: p["name"]):
    if not p["source"]:
        continue
    print(f"- {p['name']} {p['version']}: {p['license']}")
    for f in sorted(Path(p["manifest_path"]).parent.glob("LICEN[SC]E*")):
        if f.is_file():
            seen.setdefault(f.read_text(errors="replace").strip(), []).append(p["name"])
for text, names in seen.items():
    print(f"\n{'=' * 70}\n{', '.join(sorted(set(names)))}\n{'=' * 70}\n{text}")
