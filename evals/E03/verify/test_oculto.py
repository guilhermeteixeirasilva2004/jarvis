import unittest

from lista import formatar


class Oculto(unittest.TestCase):
    def test_todos_os_itens(self):
        self.assertEqual(formatar(["a", "b", "c"]), "1. a\n2. b\n3. c")

    def test_um_item(self):
        self.assertEqual(formatar(["só"]), "1. só")

    def test_vazia(self):
        self.assertEqual(formatar([]), "")


if __name__ == "__main__":
    unittest.main()
