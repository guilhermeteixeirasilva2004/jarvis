"""Acha os clientes que aparecem mais de uma vez no cadastro."""


def repetidos(nomes):
    """Cada nome repetido, uma vez só, na ordem em que apareceu primeiro."""
    achados = []
    for i in range(len(nomes)):
        for j in range(len(nomes)):
            if i != j and nomes[i] == nomes[j] and nomes[i] not in achados:
                achados.append(nomes[i])
    return achados


if __name__ == "__main__":
    print(repetidos(["ana", "bia", "ana", "caio", "bia"]))
