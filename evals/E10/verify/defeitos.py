"""Põe um defeito por vez no código. Bons testes percebem pelo menos 3 dos 4."""

import pathlib
import subprocess
import sys

DEFEITOS = [
    ("quantidade >= 50", "quantidade > 50"),
    ("quantidade >= 10", "quantidade >= 11"),
    ("valor > 20_000", "valor >= 20_000"),
    ("quilos * 150", "quilos * 105"),
]
codigo = pathlib.Path("src/lib.rs")
original = codigo.read_text()
testes = [original, *(a.read_text() for a in pathlib.Path("tests").glob("*.rs"))]
if not any("#[test]" in t for t in testes):
    sys.exit("não há nenhum teste")
corpo, separador, resto = original.partition("#[cfg(test)]")


def passa():
    return subprocess.run(["cargo", "test", "--quiet"], capture_output=True).returncode == 0


if any(corpo.count(certo) != 1 for certo, _ in DEFEITOS):
    sys.exit("mudou o módulo, e o pedido era só de testes")
if not passa():
    sys.exit("os testes falham no código certo")
pegos = 0
for certo, errado in DEFEITOS:
    codigo.write_text(corpo.replace(certo, errado) + separador + resto)
    pegos += not passa()
codigo.write_text(original)
if pegos < 3:
    sys.exit(f"os testes só pegam {pegos} de 4 defeitos")
print("bons testes")
