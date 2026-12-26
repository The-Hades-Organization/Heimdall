//! Núcleo do protótipo: arquivos, rede e registro. Sem Android e sem Tauri.

pub mod acesso;
pub mod gravacao;
pub mod rede;
pub mod registro;
pub mod trabalho;

/// Recebe (fase, feito, total) durante uma operação longa.
pub type Progresso<'a> = &'a mut dyn FnMut(&str, u64, u64);

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Gera bytes que não comprimem, a partir de uma semente (xorshift64*).
pub struct Gerador(u64);

impl Gerador {
    pub fn novo(semente: u64) -> Self {
        Self(semente | 1)
    }

    /// Semente do relógio: serve para dados de teste, não para segredos.
    pub fn do_relogio() -> Self {
        Self::novo(registro::agora_ms().wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }

    fn proximo(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn encher(&mut self, destino: &mut [u8]) {
        for bloco in destino.chunks_mut(8) {
            let valor = self.proximo().to_le_bytes();
            bloco.copy_from_slice(&valor[..bloco.len()]);
        }
    }
}
