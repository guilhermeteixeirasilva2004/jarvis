package main

import (
	"sync"
	"testing"
)

func TestOculto(t *testing.T) {
	contador := NovoContador()
	var grupo sync.WaitGroup
	for i := range 40 {
		grupo.Add(1)
		go func() {
			defer grupo.Done()
			for range 500 {
				contador.Visita([]string{"a", "b"}[i%2])
				_ = contador.Total() + contador.Pagina("a")
			}
		}()
	}
	grupo.Wait()
	if contador.Total() != 20000 || contador.Pagina("a") != 10000 || contador.Pagina("b") != 10000 {
		t.Errorf("contou %d", contador.Total())
	}
}
