//! Binário fino dos testes: `nexobar-central-teste <args>` = `nexobar central <args>`.
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    nexobar_central::executar(&args)
}
