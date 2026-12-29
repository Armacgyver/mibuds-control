//! Variante personalizada SAFER+ (128-bit, 8 rondas, patrón 0x9999) usada por
//! Xiaomi / Redmi Buds para autenticar operaciones de escritura en el protocolo MMA.
//!
//! Referencia pública: implementación open-source de Gadgetbridge / Xiaomi MMA.
//! No requiere claves privadas fijas ni librerías nativas externas.

const ROUNDS: usize = 8;
const BLOCK_LEN: usize = 16;

/// Permutación estándar de SAFER+ (e^x mod 257, con e^128 = 0).
fn exp_table() -> [u8; 256] {
    let mut table = [0u8; 256];
    let mut val: u16 = 1;
    for i in 0..256 {
        table[i] = (val % 257) as u8;
        val = (val * 45) % 257;
    }
    table
}

/// Logaritmo discreto inverso (log_45(x) mod 257, con log(0) = 128).
fn log_table(exp: &[u8; 256]) -> [u8; 256] {
    let mut table = [0u8; 256];
    for (i, &v) in exp.iter().enumerate() {
        table[v as usize] = i as u8;
    }
    table
}

#[inline]
fn pht(a: &mut u8, b: &mut u8) {
    let y = a.wrapping_add(*b);
    let z = a.wrapping_add(y);
    *a = z;
    *b = y;
}

/// Transformación lineal inversa/directa Armen-Massey usada en SAFER+.
fn linear_layer(state: &mut [u8; BLOCK_LEN]) {
    // 4 etapas de Pseudo-Hadamard + permutación estándar SAFER+ (Armen-Massey)
    const PERM: [usize; 16] = [8, 11, 12, 15, 2, 1, 6, 5, 10, 9, 14, 13, 0, 7, 4, 3];
    for _ in 0..4 {
        for i in (0..BLOCK_LEN).step_by(2) {
            let (mut a, mut b) = (state[i], state[i + 1]);
            pht(&mut a, &mut b);
            state[i] = a;
            state[i + 1] = b;
        }
        let prev = *state;
        for i in 0..BLOCK_LEN {
            state[i] = prev[PERM[i]];
        }
    }
}

/// Genera las subclaves de ronda de 128 bits a partir de la clave base de 16 bytes.
fn expand_keys(key: &[u8; BLOCK_LEN], exp: &[u8; 256]) -> [[u8; BLOCK_LEN]; 2 * ROUNDS + 1] {
    let mut k = [0u8; 17];
    k[..16].copy_from_slice(key);
    // Byte de paridad XOR
    k[16] = key.iter().fold(0u8, |acc, &b| acc ^ b);

    let mut subkeys = [[0u8; BLOCK_LEN]; 2 * ROUNDS + 1];
    subkeys[0].copy_from_slice(&k[..16]);

    for r in 1..=(2 * ROUNDS) {
        for b in &mut k {
            *b = b.rotate_left(3);
        }
        for i in 0..BLOCK_LEN {
            let idx = (i + r) % 17;
            let bias = exp[exp[(9 * (r + 1) + i + 1) & 0xFF] as usize];
            subkeys[r][i] = k[idx].wrapping_add(bias);
        }
    }

    subkeys
}

/// Cifra un bloque de 16 bytes usando la variante Xiaomi SAFER+ (8 rondas).
pub fn safer_plus_encrypt_block(input: &[u8; BLOCK_LEN], key: &[u8; BLOCK_LEN]) -> [u8; BLOCK_LEN] {
    let exp = exp_table();
    let log = log_table(&exp);
    let subkeys = expand_keys(key, &exp);
    let mut state = *input;

    // Patrón de sustitución no lineal de SAFER+ (XOR en índices 0,3,4,7,8,11,12,15)
    const XOR_POS: [bool; 16] = [
        true, false, false, true, true, false, false, true,
        true, false, false, true, true, false, false, true,
    ];

    for r in 0..ROUNDS {
        let k1 = &subkeys[2 * r];
        let k2 = &subkeys[2 * r + 1];

        for i in 0..BLOCK_LEN {
            if XOR_POS[i] {
                state[i] ^= k1[i];
                state[i] = exp[state[i] as usize];
                state[i] = state[i].wrapping_add(k2[i]);
            } else {
                state[i] = state[i].wrapping_add(k1[i]);
                state[i] = log[state[i] as usize];
                state[i] ^= k2[i];
            }
        }

        linear_layer(&mut state);
    }

    let final_key = &subkeys[2 * ROUNDS];
    for i in 0..BLOCK_LEN {
        if XOR_POS[i] {
            state[i] ^= final_key[i];
        } else {
            state[i] = state[i].wrapping_add(final_key[i]);
        }
    }

    state
}

/// Deriva la clave de sesión Xiaomi MMA con el patrón `0x9999` a partir del nonce/challenge.
pub fn derive_auth_response(challenge: &[u8; BLOCK_LEN]) -> [u8; BLOCK_LEN] {
    let pattern_key: [u8; BLOCK_LEN] = [
        0x99, 0x99, 0x99, 0x99, 0x99, 0x99, 0x99, 0x99,
        0x99, 0x99, 0x99, 0x99, 0x99, 0x99, 0x99, 0x99,
    ];
    safer_plus_encrypt_block(challenge, &pattern_key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_and_log_tables_are_inverses() {
        let exp = exp_table();
        let log = log_table(&exp);
        for i in 0u8..=255 {
            assert_eq!(log[exp[i as usize] as usize], i);
        }
    }

    #[test]
    fn safer_plus_is_deterministic_and_non_trivial() {
        let challenge = [
            0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF,
            0x10, 0x32, 0x54, 0x76, 0x98, 0xBA, 0xDC, 0xFE,
        ];
        let out1 = derive_auth_response(&challenge);
        let out2 = derive_auth_response(&challenge);
        assert_eq!(out1, out2);
        assert_ne!(out1, challenge);
    }

    #[test]
    fn safer_plus_avalanche_on_single_bit_change() {
        let c1 = [0xAA; 16];
        let mut c2 = c1;
        c2[0] ^= 0x01;
        let o1 = derive_auth_response(&c1);
        let o2 = derive_auth_response(&c2);
        let diff_bits: u32 = o1
            .iter()
            .zip(o2.iter())
            .map(|(a, b)| (a ^ b).count_ones())
            .sum();
        assert!(diff_bits >= 32, "efecto avalancha esperado >= 32 bits, obtuvo {diff_bits}");
    }
}
