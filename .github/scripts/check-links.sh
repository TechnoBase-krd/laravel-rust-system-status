#!/usr/bin/env bash
# Fails when a Markdown file links to a file or a heading that doesn't exist.
set -euo pipefail

python3 - <<'PY'
import pathlib, re, sys

def anchors(text):
    text = re.sub(r"```.*?```", "", text, flags=re.S)
    return {re.sub(r"[^\w\- ]", "", title.lower()).strip().replace(" ", "-")
            for title in re.findall(r"^#+ (.+)$", text, flags=re.M)}

broken = []
for file in [pathlib.Path("README.md"), pathlib.Path("CHANGELOG.md"), *pathlib.Path("docs").glob("*.md")]:
    text = re.sub(r"```.*?```", "", file.read_text(), flags=re.S)
    for link in re.findall(r"\]\(([^)\s]+)\)", text) + re.findall(r'src="([^"]+)"', text):
        if re.match(r"[a-z]+:", link):
            continue
        path, _, anchor = link.partition("#")
        target = file if not path else file.parent / path
        if not target.exists():
            broken.append(f"{file}: {link}")
        elif anchor and target.suffix == ".md" and anchor not in anchors(target.read_text()):
            broken.append(f"{file}: {link} (no such heading)")
print("\n".join(broken) or "All links work.")
sys.exit(bool(broken))
PY
