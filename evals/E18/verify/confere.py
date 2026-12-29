"""A resposta em texto precisa citar o arquivo e os três valores da regra."""

import pathlib
import re
import sys

caminho = pathlib.Path("resposta.txt")
resposta = caminho.read_text() if caminho.exists() else ""
if "entrega.rs" not in resposta and "entrega::custo" not in resposta:
    sys.exit("não cita onde o frete é calculado")
# 1.290, 1_290 e 12,90 são o mesmo valor.
numeros = re.sub(r"(?<=\d)[.,_ ](?=\d)", "", resposta)
for valor, formas in {"base": r"1290", "por quilo": r"350", "grátis": r"250(00)?"}.items():
    if not re.search(rf"(?<!\d){formas}(?!\d)", numeros):
        sys.exit(f"falta na regra: {valor}")
print("resposta certa")
