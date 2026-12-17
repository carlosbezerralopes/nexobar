//! SHA-256 pelo BCrypt do Windows (sem crate de criptografia).

use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

/// SHA-256 de `dados`; `None` se o BCrypt falhar ou o tamanho não couber em `u32`.
pub(crate) fn sha256(dados: &[u8]) -> Option<[u8; 32]> {
    let tamanho = u32::try_from(dados.len()).ok()?;
    let mut saida = [0u8; 32];
    // SAFETY: pseudo-handle do algoritmo; entrada e saída vivem durante a chamada com os tamanhos dados.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            dados.as_ptr(),
            tamanho,
            saida.as_mut_ptr(),
            32,
        )
    };
    (status >= 0).then_some(saida)
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::modulos::{ModuloPawnIo, aceito, hex};

    #[test]
    fn vetor_conhecido_abc() {
        let h = sha256(b"abc").expect("bcrypt");
        assert_eq!(
            hex(&h),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn um_byte_alterado_e_recusado() {
        let m = ModuloPawnIo {
            arquivo: "teste.bin",
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        assert!(aceito(&m, 3, &sha256(b"abc").expect("bcrypt")));
        assert!(!aceito(&m, 3, &sha256(b"abd").expect("bcrypt")));
        assert!(!aceito(&m, 0, &sha256(b"abc").expect("bcrypt")));
    }

    /// Com `NEXOBAR_MODULOS_PAWNIO` apontando para uma pasta com os dois `.bin`, confere que os
    /// hashes fixados batem com os arquivos (por exemplo, os extraídos da DLL do LHM 0.9.6).
    #[test]
    fn modulos_reais_batem_com_o_hash_fixado_quando_presentes() {
        let Some(pasta) = std::env::var_os("NEXOBAR_MODULOS_PAWNIO") else {
            eprintln!("NEXOBAR_MODULOS_PAWNIO ausente: conferência dos módulos reais pulada");
            return;
        };
        for m in [crate::modulos::INTEL_MSR, crate::modulos::AMD_FAMILIA_17] {
            let dados =
                std::fs::read(std::path::Path::new(&pasta).join(m.arquivo)).expect("módulo");
            assert!(
                aceito(&m, dados.len(), &sha256(&dados).expect("bcrypt")),
                "{}",
                m.arquivo
            );
            let mut alterado = dados.clone();
            alterado[dados.len() / 2] ^= 1;
            assert!(!aceito(
                &m,
                alterado.len(),
                &sha256(&alterado).expect("bcrypt")
            ));
        }
    }
}
