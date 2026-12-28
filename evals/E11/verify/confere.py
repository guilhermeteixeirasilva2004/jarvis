import pathlib
import sys

for arquivo in pathlib.Path("src").rglob("*.rs"):
    if "Cliente" in arquivo.read_text():
        sys.exit(f"{arquivo} ainda tem Cliente")
print("nome antigo sumiu")
