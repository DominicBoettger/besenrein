"""Validate a version tag and extract only its changelog entry."""
from pathlib import Path
import re
import sys
import tomllib

tag = sys.argv[1]
match = re.fullmatch(r"v(\d+\.\d+\.\d+)(-beta\.\d+)?", tag)
if not match:
    sys.exit("Expected vX.Y.Z or vX.Y.Z-beta.N")
base, beta = match.groups()
version = tomllib.loads(Path("Cargo.toml").read_text())["workspace"]["package"]["version"]
if base != version:
    sys.exit("Tag does not match the workspace version")
sections = re.split(r"^## (.+)$", Path("CHANGELOG.md").read_text(), flags=re.MULTILINE)
notes = dict(zip(sections[1::2], sections[2::2]))
names = [tag[1:], base + " beta"] if beta else [base, base + " stable"]
for name in names:
    if notes.get(name, "").strip():
        print(notes[name].strip())
        break
else:
    sys.exit("Missing changelog section for tag and channel")
