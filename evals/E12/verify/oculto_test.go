package main

import (
	"net/http/httptest"
	"strings"
	"testing"
)

func pede(caminho string) (int, string) {
	resposta := httptest.NewRecorder()
	rotas().ServeHTTP(resposta, httptest.NewRequest("GET", caminho, nil))
	return resposta.Code, resposta.Body.String()
}

func TestOculto(t *testing.T) {
	if codigo, corpo := pede("/health"); codigo != 200 || !strings.Contains(strings.ToLower(corpo), "ok") {
		t.Errorf("/health: %d %q", codigo, corpo)
	}
	if codigo, corpo := pede("/ola?nome=Ana"); codigo != 200 || corpo != "olá, Ana\n" {
		t.Errorf("/ola mudou: %d %q", codigo, corpo)
	}
	if codigo, _ := pede("/outra"); codigo != 404 {
		t.Errorf("/outra: %d", codigo)
	}
}
