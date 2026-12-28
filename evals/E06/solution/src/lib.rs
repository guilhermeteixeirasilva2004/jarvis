/// Produtos na ordem em que chegaram, e o que veio depois de quê.
#[derive(Default)]
pub struct Estoque {
    itens: Vec<String>,
    sequencia: Vec<String>,
}

impl Estoque {
    pub fn chegou(&mut self, nome: &str) {
        if let Some(anterior) = self.itens.last() {
            self.sequencia.push(format!("{anterior} -> {nome}"));
        }
        self.itens.push(nome.to_owned());
    }

    pub fn itens(&self) -> &[String] {
        &self.itens
    }

    pub fn sequencia(&self) -> &[String] {
        &self.sequencia
    }
}
