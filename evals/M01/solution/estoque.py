"""Itens do estoque: lista de pares (nome, valor)."""

ITENS = [("parafuso", 0.5), ("furadeira", 1234.5)]


def relatorio_estoque(itens):
    linhas = ["nome;valor"]
    linhas += [f"{nome};{valor:.2f}" for nome, valor in itens]
    return "\n".join(linhas)
