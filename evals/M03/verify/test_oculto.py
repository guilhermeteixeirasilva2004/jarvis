import unittest

from saudacao import saudacao


class Oculto(unittest.TestCase):
    def test_espanhol(self):
        texto = saudacao("Ana")
        self.assertIn("hola", texto.lower())
        self.assertIn("Ana", texto)
        self.assertNotIn("Hello", texto)


unittest.main()
