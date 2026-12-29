use crate::entrega;

pub struct Item {
    pub nome: String,
    pub centavos: u64,
    pub gramas: u64,
    pub quantidade: u64,
}

#[derive(Default)]
pub struct Carrinho {
    pub itens: Vec<Item>,
}

impl Carrinho {
    pub fn subtotal(&self) -> u64 {
        self.itens.iter().map(|item| item.centavos * item.quantidade).sum()
    }

    pub fn gramas(&self) -> u64 {
        self.itens.iter().map(|item| item.gramas * item.quantidade).sum()
    }

    /// O que o cliente paga, já com a entrega.
    pub fn total(&self) -> u64 {
        self.subtotal() + entrega::custo(self.gramas(), self.subtotal())
    }
}
