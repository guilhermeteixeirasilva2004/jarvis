#!/usr/bin/env python3
"""Formata o arquivo .rs que o Claude Code acabou de editar."""

import json
import os
import subprocess
import sys

root = os.path.realpath(os.environ.get("CLAUDE_PROJECT_DIR", "."))
path = json.load(sys.stdin).get("tool_input", {}).get("file_path", "")
path = os.path.realpath(path) if path else ""

if path.endswith(".rs") and path.startswith(root + os.sep) and os.path.isfile(path):
    # O rustfmt chamado direto não lê a edição do Cargo.toml.
    done = subprocess.run(
        ["rustfmt", "--edition", "2024", path],
        cwd=root, capture_output=True, text=True, timeout=20,
    )
    if done.returncode != 0:
        # O código 2 devolve o erro ao Claude; a edição já foi feita.
        print(done.stderr[-2000:], file=sys.stderr)
        sys.exit(2)
