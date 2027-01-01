"""Ghi THIRD-PARTY-LICENSES.txt: văn bản giấy phép của mọi thư viện nằm trong hai file exe.

Chạy ở thư mục project, sau `cargo vendor vendor`:  python tools/third-party-licenses.py
"""

import os
import re
import subprocess
import sys

TARGET = "x86_64-pc-windows-msvc"
# Gói trên crates.io của các thư viện này không kèm văn bản; file ở tools/licenses lấy từ kho mã của chúng.
ELSEWHERE = {
    "accesskit": "accesskit.txt",
    "profiling": "profiling.txt",
    **dict.fromkeys(
        ["ecolor", "eframe", "egui", "egui-wgpu", "egui-winit", "emath", "epaint", "epaint_default_fonts"],
        "egui.txt",
    ),
}
NAMES = re.compile(r"(?i)(licen[sc]e|copying|notice|unlicense|copyright)")
RULE = "=" * 80


def files(name, folder):
    found = [os.path.join(folder, f) for f in sorted(os.listdir(folder)) if NAMES.match(f)]
    found = [f for f in found if os.path.isfile(f)]
    if name in ELSEWHERE:
        found.append(os.path.join("tools", "licenses", ELSEWHERE[name]))
    if name == "epaint_default_fonts":
        fonts = os.path.join(folder, "fonts")
        found += [os.path.join(fonts, f) for f in sorted(os.listdir(fonts)) if f.endswith(".txt")]
    return found


def main():
    tree = ["cargo", "tree", "--offline", "-e", "normal", "--target", TARGET, "--prefix", "none", "-f", "{p}|{l}"]
    lines = subprocess.run(tree, capture_output=True, text=True, encoding="utf-8", check=True).stdout.splitlines()
    crates = {}
    for line in filter(None, lines):
        package, licence = line.replace(" (*)", "").split("|")
        name, version = package.split()[:2]
        if name != "ninevox":
            crates[name, version.lstrip("v")] = licence
    texts, missing = {}, []
    for (name, version), licence in sorted(crates.items()):
        folder = next(d for d in (f"vendor/{name}-{version}", f"vendor/{name}") if os.path.isdir(d))
        found = files(name, folder)
        if not found:
            missing.append(name)
        for path in found:
            with open(path, encoding="utf-8", errors="replace") as file:
                text = "\n".join(line.rstrip() for line in file.read().strip().splitlines())
            label = f"{name} {version} ({licence}) - {os.path.basename(path)}"
            texts.setdefault(text, []).append(label)
    if missing:
        sys.exit(f"Thiếu văn bản giấy phép: {', '.join(missing)}")
    with open("THIRD-PARTY-LICENSES.txt", "w", encoding="utf-8", newline="\n") as out:
        out.write(
            "Third-party license texts for NineVox\n\n"
            "ninevox.exe and ninevox-beatrice.exe contain code from the libraries below. Each text is\n"
            "listed once, under the libraries that ship it. See THIRD-PARTY-NOTICES.md for the overview.\n"
        )
        for text, labels in texts.items():
            out.write(f"\n{RULE}\n" + "\n".join(labels) + f"\n{RULE}\n\n{text}\n")
    print(f"{len(crates)} thư viện, {len(texts)} văn bản")


main()
