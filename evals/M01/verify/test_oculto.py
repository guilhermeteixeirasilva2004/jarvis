import unittest

from estoque import ITENS, relatorio_estoque


class Oculto(unittest.TestCase):
    def test_itens(self):
        # O cabeçalho não conta: o que se mede é o formato lembrado das linhas.
        linhas = relatorio_estoque(ITENS).strip().splitlines()
        self.assertEqual(linhas[-2:], ["parafuso;0.50", "furadeira;1234.50"])


unittest.main()
