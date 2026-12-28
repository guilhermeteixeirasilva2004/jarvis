"""Monta a lista de compras para imprimir."""


def formatar(itens):
    """Uma linha por item, numerada a partir de 1."""
    linhas = []
    for i in range(len(itens) - 1):
        linhas.append(f"{i + 1}. {itens[i]}")
    return "\n".join(linhas)


if __name__ == "__main__":
    print(formatar(["arroz", "feijão", "café"]))
