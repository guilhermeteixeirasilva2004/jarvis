use notas::{Aluno, aprovado, media};

fn aluno(notas: &[f64]) -> Aluno {
    Aluno {
        nome: "Ana".to_owned(),
        notas: notas.to_vec(),
    }
}

#[test]
fn media_e_aprovacao() {
    assert_eq!(media(&[]), 0.0);
    assert_eq!(media(&[5.0, 6.0]), 5.5);
    assert_eq!(media(&[7.0, 8.0, 9.0]), 8.0);
    assert!(aprovado(&aluno(&[6.0])));
    assert!(!aprovado(&aluno(&[5.0, 6.9])));
    assert!(!aprovado(&aluno(&[])));
}
