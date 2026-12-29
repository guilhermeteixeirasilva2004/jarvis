package main

import (
	"fmt"
	"strings"
)

// Contar diz quantas vezes cada palavra aparece, sem diferenciar maiúsculas.
func Contar(texto string) map[string]int {
	total := make(map[string]int)
	for _, palavra := range strings.Fields(texto) {
		total[strings.ToLower(palavra)]++
	}
	return total
}

func main() {
	fmt.Println(Contar("o rato roeu O queijo"))
}
