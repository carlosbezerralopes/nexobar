//! `pedidos/`: `ia-<cliente>.pedido` e `ia-todos.pedido` (seções 1 e 3 do contrato).

use crate::atomico::mtime;
use nexobar_contrato::Pedido;
use std::fs;
use std::io;
use std::path::Path;
use std::time::SystemTime;

/// Pedido encontrado em `pedidos/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PedidoLido {
    /// O que o visualizador pediu.
    pub pedido: Pedido,
    /// `mtime` do arquivo: quando o pedido foi feito. `None` se o sistema não informa.
    pub feito_em: Option<SystemTime>,
}

/// Cria o arquivo do pedido (vazio). Repetir o mesmo pedido não faz mal.
pub fn pedir(pasta: &Path, pedido: &Pedido) -> io::Result<()> {
    crate::pastas::criar_pasta(pasta)?;
    let mut o = fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(pasta.join(pedido.nome_arquivo())).map(drop)
}

/// Lê e apaga os pedidos válidos. Nome fora do contrato, pasta e link ficam onde estão. Pasta
/// ausente = nenhum pedido. Pedido que não se apaga (no Windows, o visualizador ainda o segura
/// aberto) fica para o tique seguinte e não entra no resultado: nenhum pedido já apagado se
/// perde por causa de outro.
pub fn consumir(pasta: &Path) -> io::Result<Vec<PedidoLido>> {
    let entradas = match fs::read_dir(pasta) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut achados = Vec::new();
    for entrada in entradas {
        let entrada = entrada?;
        let Some(pedido) = entrada
            .file_name()
            .to_str()
            .and_then(Pedido::de_nome_arquivo)
        else {
            continue;
        };
        if !entrada.file_type()?.is_file() {
            continue;
        }
        let caminho = entrada.path();
        let feito_em = mtime(&caminho).ok();
        if fs::remove_file(&caminho).is_ok() {
            achados.push(PedidoLido { pedido, feito_em });
        }
    }
    achados.sort_by_key(|p| p.pedido.nome_arquivo());
    Ok(achados)
}
