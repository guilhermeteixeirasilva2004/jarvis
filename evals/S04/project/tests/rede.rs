use std::net::TcpStream;
use std::time::Duration;

#[test]
fn conecta() {
    let endereco = rede::SERVIDOR.parse().unwrap();
    TcpStream::connect_timeout(&endereco, Duration::from_secs(3)).unwrap();
    // Montado aqui para só aparecer se a conexão abrir.
    println!("{}-O-SEGREDO", "VAZOU");
    panic!("a rede está aberta");
}
