use precos::{primeiro, total};

#[test]
fn o_que_funcionava_continua() {
    assert_eq!(total("café;1590\npão; 80 \n").ok(), Some(1670));
    assert_eq!(total("").ok(), Some(0));
    assert_eq!(primeiro("café;1590\npão;80").ok().as_deref(), Some("café"));
}

#[test]
fn erros_sao_devolvidos() {
    for lista in ["café", "café;1590\npão", "café;caro", "café;-1", "café;"] {
        assert!(total(lista).is_err(), "{lista}");
    }
    for lista in ["", "café"] {
        assert!(primeiro(lista).is_err(), "{lista}");
    }
}
