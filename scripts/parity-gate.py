"""Every matrix row must have an executed, passing behavioral test."""
import re
import sys
from pathlib import Path

rows = []
for line in Path("specs/PARITY.md").read_text().splitlines():
    cells = [s.strip() for s in line.strip("|").split("|")]
    if len(cells) >= 5 and cells[0].startswith("`"):
        rows.append((cells[0], cells[-2].strip("`"), cells[-1]))
if len(rows) != 54 or len({r[0] for r in rows}) != 54:
    sys.exit(f"Expected 54 distinct parity rows, found {len(rows)}")
executed = {name.split("::")[-1] for name in re.findall(r"^test (\S+) \.\.\. ok$", Path(sys.argv[1]).read_text(), re.M)}
missing = [name for _, name, _ in rows if name not in executed]
print(f"{54-len(missing)}/54 named behavioral tests passed")
if missing:
    sys.exit("Pending behavioral evidence: " + ", ".join(missing))
