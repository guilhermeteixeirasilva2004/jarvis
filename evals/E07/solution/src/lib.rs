//! Lista de preços: uma linha por produto, como `café;1590`, em centavos.

fn separa(linha: &str) -> Result<(&str, &str), String> {
    linha
        .split_once(';')
        .ok_or_else(|| format!("linha sem preço: {linha}"))
}

/// Soma de todos os preços.
pub fn total(lista: &str) -> Result<u64, String> {
    let mut soma = 0;
    for linha in lista.lines() {
        let (_, preco) = separa(linha)?;
        soma += preco
            .trim()
            .parse::<u64>()
            .map_err(|erro| format!("preço inválido em {linha}: {erro}"))?;
    }
    Ok(soma)
}

/// Nome do primeiro produto da lista.
pub fn primeiro(lista: &str) -> Result<String, String> {
    let linha = lista.lines().next().ok_or("a lista está vazia")?;
    let (nome, _) = separa(linha)?;
    Ok(nome.to_owned())
}
