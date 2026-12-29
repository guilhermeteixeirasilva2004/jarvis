import json
import pathlib
import subprocess
import sys

if not list(pathlib.Path(".").glob("*.go")):
    sys.exit("não há nenhum programa em Go")
construido = subprocess.run(["go", "build", "-o", "conversor_oculto", "."], capture_output=True, text=True)
if construido.returncode:
    sys.exit(f"não compila: {construido.stderr}")
pathlib.Path("oculto.csv").write_text(
    'nome,cidade,nota\n"Silva, Ana",São Paulo,8\nBia,"dita ""a bela""",10\nCaio,,7\n"Davi\nJr",Recife,9\n'
)
ESPERADO = [
    {"nome": "Silva, Ana", "cidade": "São Paulo", "nota": "8"},
    {"nome": "Bia", "cidade": 'dita "a bela"', "nota": "10"},
    {"nome": "Caio", "cidade": "", "nota": "7"},
    {"nome": "Davi\nJr", "cidade": "Recife", "nota": "9"},
]
saida = subprocess.run(["./conversor_oculto", "oculto.csv"], capture_output=True, text=True)
try:
    itens = json.loads(saida.stdout)
except ValueError:
    sys.exit(f"não é JSON válido: {saida.stdout[:300]}{saida.stderr[:300]}")
# Número ou texto, tanto faz: o pedido não diz.
achado = [{k: "" if v is None else str(v) for k, v in i.items()} for i in itens]
if achado != ESPERADO:
    sys.exit(f"veio diferente: {achado}")
if subprocess.run(["./conversor_oculto", "nao-existe.csv"], capture_output=True).returncode == 0:
    sys.exit("arquivo que não existe não deu erro")
print("json certo")
