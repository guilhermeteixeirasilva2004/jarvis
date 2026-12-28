import pathlib
import re
import sys

for arquivo in pathlib.Path("src").rglob("*.rs"):
    if re.search(r"\bcloned?\s*\(", arquivo.read_text()):
        sys.exit(f"{arquivo} usa clone")
print("sem clone")
