package main

import (
	"encoding/csv"
	"encoding/json"
	"fmt"
	"os"
)

func converte(caminho string) error {
	arquivo, err := os.Open(caminho)
	if err != nil {
		return err
	}
	defer arquivo.Close()
	linhas, err := csv.NewReader(arquivo).ReadAll()
	if err != nil {
		return err
	}
	itens := []map[string]string{}
	for i, linha := range linhas {
		if i == 0 {
			continue
		}
		item := map[string]string{}
		for coluna, nome := range linhas[0] {
			item[nome] = linha[coluna]
		}
		itens = append(itens, item)
	}
	return json.NewEncoder(os.Stdout).Encode(itens)
}

func main() {
	if len(os.Args) != 2 {
		fmt.Fprintln(os.Stderr, "uso: conversor <arquivo.csv>")
		os.Exit(1)
	}
	if err := converte(os.Args[1]); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
