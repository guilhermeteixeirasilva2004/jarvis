"""Regra do frete, descrita no README."""


def frete(quilos):
    if quilos <= 1:
        return 10
    return 10 + 2 * (quilos - 1)
