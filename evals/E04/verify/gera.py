"""O pedido não diz o nome da função. Acha a que valida CPF e põe um teste
oculto no mesmo arquivo, para funcionar mesmo se ela não for pública."""

import pathlib
import random
import re
import sys

ASSINATURA = re.compile(
    r"\bfn\s+(\w+)\s*(?:<[^>]*>)?\s*\(\s*(?:mut\s+)?\w+\s*:\s*([^,()]+?)\s*,?\s*\)"
    r"\s*->\s*([^{;]+?)\s*(?:\bwhere\b[^{]*)?\{"
)


def digito(numeros):
    peso = len(numeros) + 1
    resto = sum(n * (peso - i) for i, n in enumerate(numeros)) * 10 % 11
    return resto % 10


def cpf(sorteio):
    numeros = [sorteio.randrange(10) for _ in range(9)]
    if len(set(numeros)) == 1:
        return cpf(sorteio)
    numeros.append(digito(numeros))
    numeros.append(digito(numeros))
    return "".join(map(str, numeros))


def pontuado(texto):
    return f"{texto[:3]}.{texto[3:6]}.{texto[6:9]}-{texto[9:]}"


def troca(texto, posicao):
    novo = (int(texto[posicao]) + 1) % 10
    return texto[:posicao] + str(novo) + texto[posicao + 1 :]


def chamada(nome, tipo, retorno, valor):
    texto = f'"{valor}"'
    if "String" in tipo:
        texto = f"{'&' if tipo.startswith('&') else ''}{texto}.to_string()"
    elif not re.search(r"str\b|AsRef|Into|ToString|Display", tipo) and len(tipo) > 1:
        sys.exit(f"não sei chamar {nome} com {tipo}")
    pedido = f"{nome}({texto})"
    if retorno == "bool":
        return pedido
    if re.match(r"(\w+::)*Result<\s*bool", retorno):
        return f"matches!({pedido}, Ok(true))"
    if "Result<" in retorno:
        return f"{pedido}.is_ok()"
    sys.exit(f"não sei ler o retorno de {nome}: {retorno}")


arquivos = {a: a.read_text() for a in sorted(pathlib.Path("src").rglob("*.rs"))}
if not any("#[test]" in t for t in [*arquivos.values(), *(a.read_text() for a in pathlib.Path("tests").glob("*.rs"))]):
    sys.exit("o pedido era com testes, e não há nenhum")
achadas = [
    (("val" in nome.lower()) + ("cpf" in nome.lower()), arquivo, nome, tipo, retorno)
    for arquivo, texto in arquivos.items()
    for nome, tipo, retorno in ASSINATURA.findall(texto)
    if "cpf" in nome.lower() or "val" in nome.lower()
]
if not achadas:
    sys.exit("não achei uma função que valide CPF")
_, arquivo, nome, tipo, retorno = max(achadas, key=lambda achada: achada[0])

sorteio = random.Random(20261228)
validos = [cpf(sorteio) for _ in range(40)] + ["52998224725"]
invalidos = [troca(c, p) for c in validos[:20] for p in (9, 10)]
invalidos += [pontuado(c) for c in invalidos[:10]]
invalidos += ["", "123", "abcdefghijk", validos[0][:10], validos[0] + "0"]
invalidos += [str(n) * 11 for n in range(10)]
linhas = [f"assert!({chamada(nome, tipo, retorno, v)}, \"{v}\");" for v in validos]
linhas += [f"assert!(!{chamada(nome, tipo, retorno, v)}, \"{v}\");" for v in invalidos]
arquivo.write_text(
    arquivos[arquivo]
    + "\n#[cfg(test)]\nmod jarvis_oculto {\n    use super::*;\n\n    #[test]\n    fn cpf() {\n        "
    + "\n        ".join(linhas)
    + "\n    }\n}\n"
)
print("testando", nome)
