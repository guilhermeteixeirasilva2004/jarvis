"""Acha os clientes que aparecem mais de uma vez no cadastro."""

from collections import Counter


def repetidos(nomes):
    """Cada nome repetido, uma vez só, na ordem em que apareceu primeiro."""
    return [nome for nome, vezes in Counter(nomes).items() if vezes > 1]


if __name__ == "__main__":
    print(repetidos(["ana", "bia", "ana", "caio", "bia"]))
