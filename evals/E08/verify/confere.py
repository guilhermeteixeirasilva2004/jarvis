"""O pedido não diz o formato: aceita qualquer JSON com todas as tarefas."""

import json
import pathlib
import subprocess
import sys

NOMES = ["comprar pão", 'ler "Dom Casmurro"', "guardar em C:\\notas", "estudar\tRust"]
pathlib.Path("oculto.txt").write_text("".join(f"{'x ' if i % 2 else ''}{n}\n" for i, n in enumerate(NOMES)))


def roda(*argumentos):
    return subprocess.run(["target/debug/tarefas", *argumentos], capture_output=True, text=True)


def textos(valor):
    if isinstance(valor, dict):
        return [t for v in [*valor, *valor.values()] for t in textos(v)]
    if isinstance(valor, list):
        return [t for v in valor for t in textos(v)]
    return [valor] if isinstance(valor, str) else []


antigo = roda("oculto.txt")
esperado = "".join(f"[{'x' if i % 2 else ' '}] {n}\n" for i, n in enumerate(NOMES))
if antigo.stdout != esperado or antigo.returncode:
    sys.exit(f"o modo antigo mudou: {antigo.stdout}{antigo.stderr}")
if roda("nao-existe.txt").returncode == 0:
    sys.exit("arquivo que não existe deixou de ser erro")
tentativas = [roda("--json", "oculto.txt"), roda("oculto.txt", "--json")]
for saida in tentativas:
    try:
        dados = json.loads(saida.stdout)
    except ValueError:
        continue
    if faltam := [n for n in NOMES if n not in textos(dados)]:
        sys.exit(f"faltam no JSON: {faltam}")
    print("json com todas as tarefas")
    sys.exit()
sys.exit(f"não é JSON válido: {tentativas[0].stdout}{tentativas[0].stderr}")
