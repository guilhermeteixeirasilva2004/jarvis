/// Produtos na ordem em que chegaram, e o que veio depois de quê.
#[derive(Default)]
pub struct Estoque {
    itens: Vec<String>,
    sequencia: Vec<String>,
}

impl Estoque {
    pub fn chegou(&mut self, nome: &str) {
        let anterior = self.itens.last();
        self.itens.push(nome.to_owned());
        if let Some(anterior) = anterior {
            self.sequencia.push(format!("{anterior} -> {nome}"));
        }
    }

    pub fn itens(&self) -> &[String] {
        &self.itens
    }

    pub fn sequencia(&self) -> &[String] {
        &self.sequencia
    }
}
