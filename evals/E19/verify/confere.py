import pathlib
import subprocess
import sys

programa = pathlib.Path("target/debug/servidor").resolve()
for numero, (config, esperado) in enumerate([
    ("nome = loja\nporta = 9123\n", "loja na porta 9123"),
    ("# porta = 1\nporta=80\nnome=x\n", "x na porta 80"),
    ("nome = loja\n", "loja na porta 8080"),
    (None, "servidor na porta 8080"),
]):
    pasta = pathlib.Path(f"oculto{numero}")
    pasta.mkdir()
    if config is not None:
        (pasta / "config.txt").write_text(config)
    saida = subprocess.run([programa], cwd=pasta, capture_output=True, text=True)
    if saida.stdout.strip() != esperado:
        sys.exit(f"com {config!r}, esperava {esperado!r} e veio {saida.stdout!r} {saida.stderr!r}")
print("porta certa")
