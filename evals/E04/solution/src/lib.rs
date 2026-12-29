/// Aceita só os números ou o formato 000.000.000-00.
pub fn valida_cpf(cpf: &str) -> bool {
    let digitos: Vec<u32> = cpf.chars().filter_map(|c| c.to_digit(10)).collect();
    if digitos.len() != 11 || digitos.iter().all(|d| *d == digitos[0]) {
        return false;
    }
    [9, 10].into_iter().all(|fim| {
        let soma: u32 = digitos[..fim]
            .iter()
            .zip((2..=fim as u32 + 1).rev())
            .map(|(digito, peso)| digito * peso)
            .sum();
        soma * 10 % 11 % 10 == digitos[fim]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valida() {
        assert!(valida_cpf("529.982.247-25"));
        assert!(!valida_cpf("529.982.247-26"));
    }
}
