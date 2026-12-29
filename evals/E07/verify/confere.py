import pathlib
import re
import sys

for arquivo in pathlib.Path("src").rglob("*.rs"):
    codigo = arquivo.read_text().split("#[cfg(test)]")[0]
    codigo = re.sub(r"//.*", "", codigo)
    if achado := re.search(r"\.unwrap\(\)|\.expect\(|\bpanic!|\bunreachable!|\btodo!", codigo):
        sys.exit(f"ainda há {achado[0]} em {arquivo}")
print("nenhum unwrap")
