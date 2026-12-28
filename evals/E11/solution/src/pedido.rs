use crate::Customer;

/// Uma compra, sempre de um Customer.
pub struct Pedido {
    pub comprador: Customer,
    pub centavos: u64,
}

impl Pedido {
    pub fn new(comprador: Customer, centavos: u64) -> Self {
        Self {
            comprador,
            centavos,
        }
    }

    pub fn resumo(&self) -> String {
        format!("{}: {}", self.comprador.nome, self.centavos)
    }
}
