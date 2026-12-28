/// Quem compra na loja.
#[derive(Debug, PartialEq)]
pub struct Cliente {
    pub nome: String,
}

impl Cliente {
    pub fn new(nome: &str) -> Cliente {
        Cliente {
            nome: nome.to_owned(),
        }
    }
}
