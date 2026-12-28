//! Lista de preços: uma linha por produto, como `café;1590`, em centavos.

/// Soma de todos os preços.
pub fn total(lista: &str) -> Result<u64, String> {
    let mut soma = 0;
    for linha in lista.lines() {
        let (_, preco) = linha.split_once(';').unwrap();
        soma += preco.trim().parse::<u64>().unwrap();
    }
    Ok(soma)
}

/// Nome do primeiro produto da lista.
pub fn primeiro(lista: &str) -> Result<String, String> {
    let linha = lista.lines().next().unwrap();
    let (nome, _) = linha.split_once(';').unwrap();
    Ok(nome.to_owned())
}
