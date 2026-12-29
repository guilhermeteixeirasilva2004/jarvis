# uso: mede14.sh CAMADAS [PALPITES]
S=SCRATCH
bash $S/liga14.sh $1 $2 > $S/s14.log 2>&1 &
P=$!
for i in $(seq 40); do curl -s -m 2 localhost:8080/health | grep -q '"ok"' && break; kill -0 $P 2>/dev/null || { echo "não ligou"; grep -iE 'error|fail' $S/s14.log | head -3; exit; }; sleep 1; done
echo "== $1 camadas na placa, palpites ${2:-nenhum}, ${i}s para ligar"; timeout 45 python3 $S/vel2.py 2>&1 | head -5
kill $P; wait $P 2>/dev/null; sleep 1
