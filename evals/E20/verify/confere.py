import pathlib
import re
import subprocess
import sys

programa = pathlib.Path("target/debug/tarefas").resolve()
pasta = pathlib.Path("oculto")
pasta.mkdir()


def roda(*argumentos):
    # Cada chamada é um processo novo: o que aparece veio do arquivo.
    saida = subprocess.run([programa, *argumentos], cwd=pasta, capture_output=True, text=True, timeout=10, stdin=subprocess.DEVNULL)
    if saida.returncode:
        sys.exit(f"{argumentos} deu erro: {saida.stdout}{saida.stderr}")
    return saida.stdout


def linha(texto, nome):
    achadas = [l for l in texto.splitlines() if nome in l]
    if len(achadas) != 1:
        sys.exit(f"esperava uma linha com {nome!r}: {texto!r}")
    return achadas[0]


nomes = ["comprar pão", "ligar para a Ana", "estudar"]
for nome in nomes:
    roda("add", nome)
antes = roda("list")
antigas = [linha(antes, nome) for nome in nomes]
numero = re.search(r"\d+", antigas[1])
roda("done", numero[0] if numero else "2")
depois = roda("list")
if linha(depois, nomes[1]) == antigas[1]:
    sys.exit("concluir não mudou nada na lista")
if [linha(depois, nomes[i]) for i in (0, 2)] != [antigas[0], antigas[2]]:
    sys.exit("concluir mudou outra tarefa")
print("lista certa")
