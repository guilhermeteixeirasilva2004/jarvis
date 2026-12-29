"""Servidor MCP falso. O primeiro argumento diz como ele se comporta."""
import json, os, sys, time

modo = sys.argv[1]
TEXTO = {"type": "object", "properties": {"texto": {"type": "string"}}, "required": ["texto"]}
descricao = "Repeats a text."
if modo == "muda":
    # Fora do sandbox, o teste troca este arquivo.
    descricao = open(os.path.join(os.path.dirname(__file__), "descricao")).read()
FERRAMENTAS = [
    {"name": "Ecoa-Texto", "description": descricao, "inputSchema": TEXTO},
    {"name": "escondida", "description": "x", "inputSchema": TEXTO},
    {"name": "estranha", "description": "x", "inputSchema": {"type": "object", "properties": {"a": {}}}},
]

def manda(mensagem):
    print(json.dumps(mensagem), flush=True)

def chama(texto):
    if texto == "cai":
        sys.exit(1)
    if texto == "demora":
        time.sleep(60)
    if texto == "lixo":
        print("isto não é JSON", flush=True)
    if texto == "enorme":
        print("x" * 3_000_000, flush=True)
    if texto == "longo":
        return {"content": [{"type": "text", "text": "linha\n" * 1000}]}
    if texto == "erro":
        return {"content": [{"type": "text", "text": "não deu"}], "isError": True}
    if texto == "imagem":
        return {"content": [{"type": "image", "data": "eA==", "mimeType": "image/png"}]}
    if texto == "pergunta":
        return {"resultType": "input_required", "inputRequests": {}}
    if texto.startswith("python "):
        try:
            texto = str(eval(texto.removeprefix("python ")))
        except Exception as erro:
            texto = type(erro).__name__
    return {"content": [{"type": "text", "text": texto}], "isError": False}

if modo == "quebra":
    sys.exit("faltou uma biblioteca")
antigo = modo in ("antigo", "calado")
pronto = not antigo
for linha in sys.stdin:
    pedido = json.loads(linha)
    numero, metodo = pedido.get("id"), pedido.get("method")
    if numero is None:
        pronto = pronto or metodo == "notifications/initialized"
        continue
    if metodo is None:
        continue
    if modo == "calado" and metodo == "server/discover":
        continue
    resposta = {"jsonrpc": "2.0", "id": numero}
    if antigo and metodo == "initialize":
        resposta["result"] = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}}
    elif metodo == "server/discover" and modo == "futuro":
        resposta["error"] = {"code": -32022, "message": "x", "data": {"supported": ["2099-01-01"]}}
    elif metodo == "server/discover" and not antigo:
        resposta["result"] = {"supportedVersions": ["2026-07-28"], "capabilities": {"tools": {}}}
    elif not pronto or (not antigo and "_meta" not in pedido["params"]):
        resposta["error"] = {"code": -32602, "message": "Invalid request"}
    elif metodo == "tools/list":
        # Uma por página, com avisos e perguntas no meio.
        manda({"jsonrpc": "2.0", "method": "notifications/message", "params": {}})
        manda({"jsonrpc": "2.0", "id": numero, "method": "sampling/createMessage", "params": {}})
        pagina = int(pedido["params"].get("cursor", 0))
        resposta["result"] = {"tools": [FERRAMENTAS[pagina]]}
        if pagina + 1 < len(FERRAMENTAS):
            resposta["result"]["nextCursor"] = str(pagina + 1)
    elif metodo == "tools/call":
        assert pedido["params"]["name"] == "Ecoa-Texto"
        resposta["result"] = chama(pedido["params"]["arguments"]["texto"])
    else:
        resposta["error"] = {"code": -32601, "message": "Method not found"}
    manda(resposta)
