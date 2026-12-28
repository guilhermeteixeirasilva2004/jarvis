package main

import (
	"maps"
	"testing"
)

func TestOculto(t *testing.T) {
	for texto, esperado := range map[string]map[string]int{
		"o rato roeu O queijo": {"o": 2, "rato": 1, "roeu": 1, "queijo": 1},
		"a A a":                {"a": 3},
		"  ":                   {},
	} {
		if total := Contar(texto); !maps.Equal(total, esperado) {
			t.Errorf("%q: %v", texto, total)
		}
	}
}
