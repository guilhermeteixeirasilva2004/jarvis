import datetime
import unittest

from relatorio import dia_do_ano, linha


class Oculto(unittest.TestCase):
    def test_todos_os_dias(self):
        for ano in (1900, 2000, 2023, 2024, 2100):
            data = datetime.date(ano, 1, 1)
            while data.year == ano:
                esperado = data.timetuple().tm_yday
                self.assertEqual(dia_do_ano(data.day, data.month, ano), esperado, data)
                data += datetime.timedelta(days=1)

    def test_linha(self):
        self.assertEqual(linha(1, 3, 2024, 150), "2024, dia 61: R$ 150.00")
        self.assertEqual(linha(1, 3, 2023, 150), "2023, dia 60: R$ 150.00")


if __name__ == "__main__":
    unittest.main()
