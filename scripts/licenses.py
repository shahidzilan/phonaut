"""Writes src-tauri/licenses.txt, the notices of everything that ships inside Phonaut.
Run it after changing a dependency: python scripts/licenses.py"""
import json
import re
import subprocess
from pathlib import Path

HERE = Path(__file__).parent
APP = HERE.parent / "src-tauri"
TARGETS = ["x86_64-pc-windows-msvc", "aarch64-apple-darwin", "x86_64-apple-darwin", "x86_64-unknown-linux-gnu"]
BUNDLED = [
    ("Speech model: Cohere Transcribe 2.0 Nano, by Cohere Labs, under the Apache License 2.0\n"
     "https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano\n"
     "Changed: converted to GGUF and quantized (Q4_K_M) by the Handy project\n"
     "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf", "apache-2.0.txt"),
    ("Typeface: Literata", "literata.txt"),
    ("Typeface: Instrument Sans", "instrument-sans.txt"),
    ("Icons: Lucide", "lucide.txt"),
    ("Matrix routines from llamafile, inside the speech engine", "llamafile.txt"),
    ("Microsoft Edge WebView2 loader, in the Windows version", "webview2.txt"),
]
MIT = (HERE / "notices" / "llamafile.txt").read_text(encoding="utf-8").split("\n", 1)[1]
RULE = "\n\n" + "=" * 78 + "\n\n"


def shipped():
    """Every crate that ends up in the program on any system, without build tools."""
    command = ["cargo", "metadata", "--format-version", "1", "--locked"]
    for target in TARGETS:
        command += ["--filter-platform", target]
    found = json.loads(subprocess.run(command, cwd=APP, check=True, capture_output=True, encoding="utf-8").stdout)
    nodes = {n["id"]: n for n in found["resolve"]["nodes"]}
    root, seen = found["resolve"]["root"], set()
    todo = [root]
    while todo:
        if (crate := todo.pop()) in seen:
            continue
        seen.add(crate)
        todo += [d["pkg"] for d in nodes[crate]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    return sorted((p for p in found["packages"] if p["id"] in seen - {root}), key=lambda p: p["name"])


def notices(crate):
    folder = Path(crate["manifest_path"]).parent
    files = [f for f in folder.rglob("*") if f.is_file() and re.match(r"(?i)(licen[sc]e|copying|copyright|notice|unlicense)", f.name)
             and f.suffix.lower() not in (".rs", ".py", ".json", ".toml", ".html")]
    if "MIT" in (crate["license"] or "") and re.search(" OR |/", crate["license"]):  # MIT is enough where there is a choice
        files = [f for f in files if "mit" in f.name.lower()] or files
    return [f.read_text(encoding="utf-8", errors="replace").strip() for f in sorted(files)]


def main():
    out = ["Phonaut contains the work of many people. These are their names and terms.\n"
           "The source of every package below is at https://crates.io/crates/ followed by its name."]
    out += [f"{title}\n\n{(HERE / 'notices' / file).read_text(encoding='utf-8').strip()}" for title, file in BUNDLED]
    crates, users, texts = shipped(), {}, {}
    for crate in crates:
        name = f"{crate['name']} {crate['version']} ({crate['license'] or 'see below'})"
        source = f"The package has no license file of its own. Its source: {crate['repository'] or 'https://crates.io/crates/' + crate['name']}"
        if "MIT" in (crate["license"] or ""):
            source += f"\n\nCopyright {', '.join(crate['authors']) or 'the authors of ' + crate['name']}\n{MIT}"
        for text in notices(crate) or [source.strip()]:
            key = re.sub(r"\W+", " ", text).lower()
            texts.setdefault(key, text)
            users.setdefault(key, []).append(name)
    out += ["\n".join(dict.fromkeys(users[key])) + "\n\n" + text for key, text in texts.items()]
    (APP / "licenses.txt").write_text(RULE.join(out) + "\n", encoding="utf-8", newline="\r\n")  # Notepad on older Windows needs \r\n
    unnamed = [c["name"] for c in crates if not c["license"] and not notices(c)]
    print(f"{len(crates)} crates, {len(texts)} different notices", f"- without any license: {unnamed}" if unnamed else "")


main()
