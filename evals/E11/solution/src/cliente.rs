/// Quem compra na loja.
#[derive(Debug, PartialEq)]
pub struct Customer {
    pub nome: String,
}

impl Customer {
    pub fn new(nome: &str) -> Customer {
        Customer {
            nome: nome.to_owned(),
        }
    }
}
