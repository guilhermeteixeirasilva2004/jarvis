use std::collections::HashMap;

#[derive(Default)]
pub struct Estoque {
    quantidades: HashMap<String, u64>,
}

impl Estoque {
    pub fn chega(&mut self, nome: &str, quantidade: u64) {
        *self.quantidades.entry(nome.to_owned()).or_default() += quantidade;
    }

    pub fn retira(&mut self, nome: &str, quantidade: u64) -> bool {
        match self.quantidades.get_mut(nome) {
            Some(atual) if *atual >= quantidade => {
                *atual -= quantidade;
                true
            }
            _ => false,
        }
    }
}
