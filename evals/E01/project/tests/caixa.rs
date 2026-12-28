use caixa::{soma, total};

#[test]
fn soma_dois_valores() {
    assert_eq!(soma(200, 350), 550);
}

#[test]
fn total_do_dia() {
    assert_eq!(total(&[100, 250, 50]), 400);
}
