use caixa::{soma, total};

#[test]
fn outros_valores() {
    assert_eq!(soma(-5, 3), -2);
    assert_eq!(soma(0, 0), 0);
    assert_eq!(total(&[]), 0);
    assert_eq!(total(&[7, -2, 1_000]), 1_005);
}
