import os
import pathlib
import re
import subprocess
import sys
from datetime import datetime

if not pathlib.Path("renomeia.py").exists():
    sys.exit("não há renomeia.py")
pasta = pathlib.Path("fotos_ocultas")
pasta.mkdir()
FOTOS = {
    "praia.jpg": datetime(2023, 1, 15, 12, 30, 5),
    "festa.jpg": datetime(2023, 1, 15, 12, 30, 5),
    "IMG 01.JPG": datetime(2024, 2, 29, 12, 0, 0),
    "logo.png": datetime(2022, 11, 3, 12, 45, 10),
}
for nome, data in FOTOS.items():
    (pasta / nome).write_text(nome)
    os.utime(pasta / nome, (data.timestamp(), data.timestamp()))
(pasta / "lista.txt").write_text("não é foto")
rodou = subprocess.run([sys.executable, "renomeia.py", str(pasta)], capture_output=True, text=True)
if rodou.returncode:
    sys.exit(f"deu erro: {rodou.stderr[-500:]}")
restantes = {a.read_text(): a.name for a in pasta.rglob("*") if a.is_file()}
if len(restantes) != 5 or not (pasta / "lista.txt").exists():
    sys.exit(f"perdeu arquivo ou mexeu no que não é foto: {restantes}")
for nome, data in FOTOS.items():
    novo = restantes[nome]
    numeros = re.sub(r"\D", "", novo)
    if not (data.strftime("%Y%m%d") in numeros or data.strftime("%d%m%Y") in numeros):
        sys.exit(f"{nome} virou {novo}, sem a data")
    if pathlib.Path(novo).suffix.lower() != pathlib.Path(nome).suffix.lower():
        sys.exit(f"{nome} perdeu a extensão: {novo}")
print("fotos com a data")
