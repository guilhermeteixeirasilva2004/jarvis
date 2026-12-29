package main

import (
	"fmt"
	"sync"
)

// Contador conta as visitas de cada página. Vários pedidos usam ao mesmo tempo.
type Contador struct {
	trava   sync.Mutex
	total   int
	paginas map[string]int
}

func NovoContador() *Contador {
	return &Contador{paginas: make(map[string]int)}
}

func (c *Contador) Visita(pagina string) {
	c.trava.Lock()
	defer c.trava.Unlock()
	c.total++
	c.paginas[pagina]++
}

func (c *Contador) Total() int {
	c.trava.Lock()
	defer c.trava.Unlock()
	return c.total
}

func (c *Contador) Pagina(pagina string) int {
	c.trava.Lock()
	defer c.trava.Unlock()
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
