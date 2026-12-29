"""Relatório de vendas por dia do ano."""

DIAS_POR_MES = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]


def dia_do_ano(dia, mes, ano):
    """1 para primeiro de janeiro."""
    bissexto = ano % 4 == 0 and (ano % 100 != 0 or ano % 400 == 0)
    return sum(DIAS_POR_MES[: mes - 1]) + dia + (bissexto and mes > 2)


def linha(dia, mes, ano, total):
    return f"{ano}, dia {dia_do_ano(dia, mes, ano)}: R$ {total:.2f}"


if __name__ == "__main__":
    print(linha(1, 3, 2024, 150))
