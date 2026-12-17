//! Binário fino dos testes: `nexobar-central-teste <args>` = `nexobar central <args>`, com dois
//! ganchos que só existem aqui (o `nexobar` de produção não lê o ambiente):
//! `NEXOBAR_CENTRAL_TESTE_GUARDA_MS` (prazo do cão de guarda, em ms) e
//! `NEXOBAR_CENTRAL_TESTE_TRAVAR` (o laço `atual` desta máquina para de bater).
use std::time::Duration;

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    nexobar_central::executar_com(&args, |aj| {
        let ms = std::env::var("NEXOBAR_CENTRAL_TESTE_GUARDA_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&v| v > 0);
        if let Some(ms) = ms {
            aj.tempos.guarda = Duration::from_millis(ms);
            aj.travar = std::env::var("NEXOBAR_CENTRAL_TESTE_TRAVAR").ok();
        }
    })
}
