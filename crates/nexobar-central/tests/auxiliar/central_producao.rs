//! `nexobar-central-producao <args>` = `nexobar central <args>`, pela mesma entrada que o
//! `nexobar` de produção chama. Os testes o rodam com as variáveis `NEXOBAR_CENTRAL_TESTE_*`
//! definidas para provar que a produção não as lê.
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    nexobar_central::executar(&args)
}
