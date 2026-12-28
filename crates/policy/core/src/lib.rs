//! Decide se uma ação pode acontecer. Determinístico: nada aqui depende do que
//! o modelo diz sobre a própria ação.

mod paths;
mod programs;
mod rules;

pub use rules::Rules;
