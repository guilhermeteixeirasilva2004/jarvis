package main

import (
	"fmt"
	"log"
	"net/http"
)

func ola(w http.ResponseWriter, r *http.Request) {
	nome := r.URL.Query().Get("nome")
	if nome == "" {
		nome = "mundo"
	}
	fmt.Fprintf(w, "olá, %s\n", nome)
}

// rotas liga cada caminho a quem responde por ele.
func rotas() *http.ServeMux {
	mux := http.NewServeMux()
	mux.HandleFunc("/ola", ola)
	return mux
}

func main() {
	log.Fatal(http.ListenAndServe("127.0.0.1:8090", rotas()))
}
