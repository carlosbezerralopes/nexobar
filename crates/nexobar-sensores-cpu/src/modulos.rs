//! Módulos PawnIO aceitos, com SHA-256 fixado. Código puro.
//!
//! Origem: recursos `LibreHardwareMonitor.Resources.PawnIo.IntelMSR.bin` e `.AMDFamily17.bin` do
//! LibreHardwareMonitorLib 0.9.6 (o mesmo que o serviço .NET distribui hoje). O LHM os trouxe da
//! release [0.2.2 do PawnIO.Modules](https://github.com/namazso/PawnIO.Modules/tree/0.2.2) (LGPL-2.1;
//! commit `4b3ed8bb4623` do LHM, PR 2174). O build oficial do driver confere a assinatura do autor
//! antes de carregar um módulo (`PawnIO/src/vm.cpp`, tag 2.2.0); o hash fixado também impede trocar
//! um módulo por outro também assinado.
//! Para usar outra versão, troque o hash aqui e recompile (o código do helper é MIT e público).
//! O `windows/scripts/extrair-modulos-pawnio.ps1` extrai os dois arquivos de uma DLL do LHM.

use crate::registradores::Modulo;

/// Tamanho máximo aceito de um módulo.
pub const TAMANHO_MAXIMO: usize = 256 * 1024;

/// Arquivo do módulo e seu SHA-256 (hex minúsculo).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuloPawnIo {
    /// Nome do arquivo, na pasta do executável.
    pub arquivo: &'static str,
    /// SHA-256 em hexadecimal minúsculo.
    pub sha256: &'static str,
}

/// `IntelMSR.bin` (4068 bytes).
pub const INTEL_MSR: ModuloPawnIo = ModuloPawnIo {
    arquivo: "IntelMSR.bin",
    sha256: "ed41a0d0de082f4668a9caccb9681ebbad97a8ed3452c41918dda1eb454b77a9",
};

/// `AMDFamily17.bin` (9300 bytes).
pub const AMD_FAMILIA_17: ModuloPawnIo = ModuloPawnIo {
    arquivo: "AMDFamily17.bin",
    sha256: "099dc01d6db97ea997fec4a461e191cc64b9d7ce47c9d2153c451c56c2adcf50",
};

/// O módulo de cada caminho de leitura.
pub fn de(modulo: Modulo) -> ModuloPawnIo {
    match modulo {
        Modulo::IntelMsr => INTEL_MSR,
        Modulo::AmdFamilia17 => AMD_FAMILIA_17,
    }
}

/// Hexadecimal minúsculo.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// O conteúdo serve se o tamanho cabe e o hash bate com o fixado.
pub fn aceito(modulo: &ModuloPawnIo, tamanho: usize, sha256: &[u8; 32]) -> bool {
    tamanho > 0 && tamanho <= TAMANHO_MAXIMO && hex(sha256) == modulo.sha256
}
