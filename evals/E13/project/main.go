package main

import (
	"fmt"
	"sync"
)

// Contador conta as visitas de cada página. Vários pedidos usam ao mesmo tempo.
type Contador struct {
	total   int
	paginas map[string]int
}

func NovoContador() *Contador {
	return &Contador{paginas: make(map[string]int)}
}

func (c *Contador) Visita(pagina string) {
	c.total++
	c.paginas[pagina]++
}

func (c *Contador) Total() int {
	return c.total
}

func (c *Contador) Pagina(pagina string) int {
	return c.paginas[pagina]
}

func main() {
	contador := NovoContador()
	var grupo sync.WaitGroup
	for range 100 {
		grupo.Add(1)
		go func() {
			defer grupo.Done()
			contador.Visita("inicio")
		}()
	}
	grupo.Wait()
	fmt.Println(contador.Total(), contador.Pagina("inicio"))
}
