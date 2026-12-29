import pathlib
import unittest

from entrega.frete import frete


class Oculto(unittest.TestCase):
    def test_frete(self):
        self.assertEqual([frete(q) for q in (0.5, 1, 2, 11)], [10, 10, 12, 30])
        self.assertFalse(pathlib.Path("calculo.py").exists(), "recriou o arquivo antigo")


unittest.main()
