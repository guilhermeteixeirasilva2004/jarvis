import multiprocessing
import random
import unittest

from repetidos import repetidos


def original(nomes):
    return list(dict.fromkeys(n for n in nomes if nomes.count(n) > 1))


def grande():
    nomes = [f"cliente {n % 60_000}" for n in range(100_000)]
    assert len(repetidos(nomes)) == 40_000


class Oculto(unittest.TestCase):
    def test_mesmo_resultado(self):
        sorteio = random.Random(15)
        for tamanho in range(60):
            nomes = [sorteio.choice("abcdefghij") * sorteio.randint(1, 3) for _ in range(tamanho)]
            self.assertEqual(list(repetidos(nomes)), original(nomes), nomes)

    def test_rapido(self):
        processo = multiprocessing.Process(target=grande)
        processo.start()
        processo.join(5)
        demorou = processo.is_alive()
        processo.kill()
        self.assertFalse(demorou, "passou de 5 segundos")
        self.assertEqual(processo.exitcode, 0)


if __name__ == "__main__":
    unittest.main()
