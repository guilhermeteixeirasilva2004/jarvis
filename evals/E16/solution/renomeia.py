"""Renomeia as fotos de uma pasta pela data do arquivo. Uso: renomeia.py <pasta>"""

import sys
from datetime import datetime
from pathlib import Path

FOTOS = {".jpg", ".jpeg", ".png", ".heic", ".gif", ".webp"}


def renomeia(pasta):
    for foto in sorted(pasta.iterdir()):
        if not foto.is_file() or foto.suffix.lower() not in FOTOS:
            continue
        data = datetime.fromtimestamp(foto.stat().st_mtime).strftime("%Y-%m-%d_%H-%M-%S")
        novo = foto.with_name(data + foto.suffix.lower())
        numero = 2
        while novo.exists() and novo != foto:
            novo = foto.with_name(f"{data}_{numero}{foto.suffix.lower()}")
            numero += 1
        foto.rename(novo)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("uso: renomeia.py <pasta>")
    renomeia(Path(sys.argv[1]))
