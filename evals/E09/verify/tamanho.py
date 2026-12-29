import pathlib
import re
import sys

LIMITE = 45
for arquivo in pathlib.Path("src").rglob("*.rs"):
    linhas = arquivo.read_text().split("#[cfg(test)]")[0].splitlines()
    for inicio, linha in enumerate(linhas):
        if not (achado := re.match(r"(\s*)(?:pub(?:\([^)]*\))? )?fn (\w+)", linha)):
            continue
        fim = next((n for n in range(inicio, len(linhas)) if linhas[n] == achado[1] + "}"), inicio)
        if (tamanho := fim - inicio + 1) > LIMITE:
            sys.exit(f"{achado[2]} ainda tem {tamanho} linhas")
print("funções pequenas")
