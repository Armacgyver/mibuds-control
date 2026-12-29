//! Variante personalizada SAFER+ (128-bit, 8 rondas, patrón 0x9999) y máquinas de
//! estado de autenticación mutua (`CommandAuth` sobre RCSP 0x50/0x51 y `RawAuth`
//! sobre SPP) usadas por Xiaomi / Redmi Buds.
//!
//! Referencia pública: implementación open-source de Gadgetbridge / Xiaomi MMA.

use super::frame::Frame;

const ROUNDS: usize = 8;
const BLOCK_LEN: usize = 16;
const PATTERN: u16 = 0x9999;

/// Bloque fijo de 16 bytes que los audífonos esperan ver cifrado bajo su reto.
pub const SEQ: [u8; BLOCK_LEN] = [
    0x11, 0x22, 0x33, 0x33, 0x22, 0x11, 0x11, 0x22,
    0x33, 0x33, 0x22, 0x11, 0x11, 0x22, 0x33, 0x33,
];

/// Mensaje de aprobación usado por `RawAuth`.
pub const AUTH_PASS: [u8; 5] = [0x02, b'p', b'a', b's', b's'];

const COEFFICIENTS: [[u8; 16]; 16] = [
    [2, 1, 1, 1, 4, 2, 1, 1, 2, 2, 4, 2, 4, 4, 16, 8],
    [2, 1, 1, 1, 4, 2, 1, 1, 1, 1, 2, 1, 2, 2, 8, 4],
    [1, 1, 4, 2, 2, 2, 4, 2, 16, 8, 4, 4, 2, 1, 1, 1],
    [1, 1, 4, 2, 1, 1, 2, 1, 8, 4, 2, 2, 2, 1, 1, 1],
    [16, 8, 2, 2, 4, 2, 4, 4, 1, 1, 4, 2, 1, 1, 2, 1],
    [8, 4, 1, 1, 2, 1, 2, 2, 1, 1, 4, 2, 1, 1, 2, 1],
    [2, 2, 4, 2, 4, 4, 16, 8, 2, 1, 1, 1, 4, 2, 1, 1],
    [1, 1, 2, 1, 2, 2, 8, 4, 2, 1, 1, 1, 4, 2, 1, 1],
    [4, 2, 4, 4, 16, 8, 2, 2, 1, 1, 2, 1, 1, 1, 4, 2],
    [2, 1, 2, 2, 8, 4, 1, 1, 1, 1, 2, 1, 1, 1, 4, 2],
    [4, 4, 16, 8, 1, 1, 2, 1, 4, 2, 1, 1, 4, 2, 2, 2],
    [2, 2, 8, 4, 1, 1, 2, 1, 4, 2, 1, 1, 2, 1, 1, 1],
    [1, 1, 2, 1, 1, 1, 4, 2, 4, 4, 16, 8, 2, 2, 4, 2],
    [1, 1, 2, 1, 1, 1, 4, 2, 2, 2, 8, 4, 1, 1, 2, 1],
    [4, 2, 1, 1, 2, 1, 1, 1, 4, 2, 2, 2, 16, 8, 4, 4],
    [4, 2, 1, 1, 2, 1, 1, 1, 2, 1, 1, 1, 8, 4, 2, 2],
];

fn pow_mod(mut base: u32, mut exp: u32, modulus: u32) -> u32 {
    let mut result = 1u32;
    base %= modulus;
    while exp > 0 {
        if (exp & 1) == 1 {
            result = (result * base) % modulus;
        }
        exp >>= 1;
        base = (base * base) % modulus;
    }
    result
}

fn exp_table() -> [u8; 256] {
    let mut table = [0u8; 256];
    for i in 0..256 {
        table[i] = if i == 128 {
            0
        } else {
            (pow_mod(45, i as u32, 257) % 256) as u8
        };
    }
    table
}

fn log_table() -> [u8; 256] {
    let mut table = [0u8; 256];
    table[0] = 128;
    for i in 1..256 {
        let val = pow_mod(45, i as u32, 257);
        if val != 256 {
            table[val as usize] = (i % 256) as u8;
        }
    }
    table
}

fn bias_table() -> [[u8; BLOCK_LEN]; 2 * ROUNDS] {
    let mut bias = [[0u8; BLOCK_LEN]; 2 * ROUNDS];
    for (i, row) in bias.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            let inner = pow_mod(45, (17 * (i + 2) + (j + 1)) as u32, 257);
            *cell = (pow_mod(45, inner, 257) % 256) as u8;
        }
    }
    bias
}

#[inline]
fn xor_bit(i: usize) -> bool {
    (PATTERN & (1 << i)) != 0
}

#[inline]
fn combine(value: u8, other: u8, i: usize) -> u8 {
    if xor_bit(i) {
        value ^ other
    } else {
        value.wrapping_add(other)
    }
}

/// Genera las 17 subclaves de 128 bits a partir de la clave base de 16 bytes.
fn expand_keys(key: &[u8; BLOCK_LEN]) -> [[u8; BLOCK_LEN]; 2 * ROUNDS + 1] {
    let bias = bias_table();
    let mut first = *key;
    first[15] ^= 6;

    let mut register = [0u8; 17];
    register[..16].copy_from_slice(&first);
    register[16] = first.iter().fold(0u8, |acc, &b| acc ^ b);

    let mut subkeys = [[0u8; BLOCK_LEN]; 2 * ROUNDS + 1];
    subkeys[0] = first;

    for key_index in 1..=(2 * ROUNDS) {
        for b in &mut register {
            *b = b.rotate_left(3);
        }
        for i in 0..BLOCK_LEN {
            subkeys[key_index][i] =
                register[(key_index + i) % 17].wrapping_add(bias[key_index - 1][i]);
        }
    }

    subkeys
}

/// Cifra un bloque de 16 bytes usando la variante exacta Xiaomi SAFER+ (8 rondas).
pub fn safer_plus_encrypt_block(plaintext: &[u8; BLOCK_LEN], key: &[u8; BLOCK_LEN]) -> [u8; BLOCK_LEN] {
    let exp = exp_table();
    let log = log_table();
    let keys = expand_keys(key);
    let mut block = *plaintext;

    for round_index in 0..ROUNDS {
        if round_index == 2 {
            for i in 0..BLOCK_LEN {
                block[i] = combine(block[i], plaintext[i], i);
            }
        }

        for i in 0..BLOCK_LEN {
            block[i] = combine(block[i], keys[2 * round_index][i], i);
            block[i] = if xor_bit(i) {
                exp[block[i] as usize]
            } else {
                log[block[i] as usize]
            };
            block[i] = if xor_bit(i) {
                keys[2 * round_index + 1][i].wrapping_add(block[i])
            } else {
                keys[2 * round_index + 1][i] ^ block[i]
            };
        }

        let prev = block;
        for (i, row) in COEFFICIENTS.iter().enumerate() {
            let mut sum: u32 = 0;
            for j in 0..BLOCK_LEN {
                sum += (row[j] as u32) * (prev[j] as u32);
            }
            block[i] = (sum & 0xFF) as u8;
        }
    }

    for i in 0..BLOCK_LEN {
        block[i] = if xor_bit(i) {
            keys[2 * ROUNDS][i] ^ block[i]
        } else {
            keys[2 * ROUNDS][i].wrapping_add(block[i])
        };
    }

    block
}

/// Respuesta al reto aleatorio de 16 bytes enviado por los audífonos.
pub fn challenge_response(challenge: &[u8; BLOCK_LEN]) -> [u8; BLOCK_LEN] {
    safer_plus_encrypt_block(&SEQ, challenge)
}

/// Alias mantenido por compatibilidad con versiones anteriores.
pub fn derive_auth_response(challenge: &[u8; BLOCK_LEN]) -> [u8; BLOCK_LEN] {
    challenge_response(challenge)
}

/// Tipo de autenticación mutua según el UUID del servicio RFCOMM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMode {
    /// Tramas RCSP `0x50` / `0x51` (UUID MIUI `0000fd2d-...`).
    Command,
    /// Protocolo binario directo SPP `0x00`/`0x01`/`0x02 "pass"` (XiaoAI / SPP estándar).
    Raw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuthStage {
    Idle,
    WaitingAnswer,
    WaitingChallenge,
    WaitingResult,
    Authenticated,
    Failed,
}

/// Máquina de estados de autenticación mutua RCSP (`0x50` / `0x51`).
pub struct CommandAuth {
    stage: AuthStage,
    seq: u8,
    expected: Option<[u8; BLOCK_LEN]>,
    peer_challenge_seq: Option<u8>,
}

impl CommandAuth {
    pub fn new() -> Self {
        Self {
            stage: AuthStage::Idle,
            seq: 0,
            expected: None,
            peer_challenge_seq: None,
        }
    }

    fn next_seq(&mut self) -> u8 {
        let s = self.seq;
        self.seq = self.seq.wrapping_add(1);
        s
    }

    pub fn is_authenticated(&self) -> bool {
        self.stage == AuthStage::Authenticated
    }

    pub fn start(&mut self, challenge: [u8; BLOCK_LEN]) -> Frame {
        self.expected = Some(challenge_response(&challenge));
        self.peer_challenge_seq = None;
        self.stage = AuthStage::WaitingAnswer;
        let mut payload = Vec::with_capacity(17);
        payload.push(0x01);
        payload.extend_from_slice(&challenge);
        let seq = self.next_seq();
        Frame::request(0x50, seq, payload)
    }

    pub fn handle_frame(&mut self, frame: &Frame) -> Result<Vec<Frame>, String> {
        match self.stage {
            AuthStage::Idle | AuthStage::Failed => {
                Err("La sesión CommandAuth no está activa".to_string())
            }
            AuthStage::Authenticated => Ok(Vec::new()),
            AuthStage::WaitingAnswer => {
                if frame.frame_type.has_status() && frame.opcode == 0x50 {
                    if frame.status.unwrap_or(0xFF) != 0x00 {
                        self.stage = AuthStage::Failed;
                        return Err(format!(
                            "Audífonos rechazaron reto 0x50 (status={:?})",
                            frame.status
                        ));
                    }
                    if frame.payload.len() != 17 || frame.payload[0] != 0x01 {
                        self.stage = AuthStage::Failed;
                        return Err("Longitud o versión inválida en respuesta 0x50".to_string());
                    }
                    let expected = self.expected.take().unwrap_or([0u8; 16]);
                    if !ct_eq(&frame.payload[1..17], &expected) {
                        self.stage = AuthStage::Failed;
                        let seq = self.next_seq();
                        let _ = seq;
                        return Err("La respuesta SAFER+ de los audífonos no coincide".to_string());
                    }
                    self.stage = AuthStage::WaitingChallenge;
                    let seq = self.next_seq();
                    Ok(vec![Frame::request(0x51, seq, vec![0x01, 0x00])])
                } else {
                    Ok(Vec::new())
                }
            }
            AuthStage::WaitingChallenge => {
                if frame.frame_type.has_status() && frame.opcode == 0x51 {
                    if frame.status.unwrap_or(0xFF) != 0x00 || frame.payload != [0x01] {
                        self.stage = AuthStage::Failed;
                        return Err("ACK inválido en resultado 0x51".to_string());
                    }
                    return Ok(Vec::new());
                }
                if !frame.frame_type.has_status() && frame.opcode == 0x50 {
                    if frame.payload.len() != 17 || frame.payload[0] != 0x01 {
                        self.stage = AuthStage::Failed;
                        return Err("Reto del dispositivo 0x50 inválido".to_string());
                    }
                    let mut peer_challenge = [0u8; BLOCK_LEN];
                    peer_challenge.copy_from_slice(&frame.payload[1..17]);
                    let answer = challenge_response(&peer_challenge);
                    self.peer_challenge_seq = Some(frame.seq);
                    self.stage = AuthStage::WaitingResult;
                    let mut payload = Vec::with_capacity(17);
                    payload.push(0x01);
                    payload.extend_from_slice(&answer);
                    Ok(vec![Frame::response(0x50, 0x00, frame.seq, payload)])
                } else {
                    Ok(Vec::new())
                }
            }
            AuthStage::WaitingResult => {
                if !frame.frame_type.has_status() && frame.opcode == 0x51 {
                    if frame.payload.len() != 2 {
                        self.stage = AuthStage::Failed;
                        return Err("Resultado 0x51 inválido".to_string());
                    }
                    let ack = Frame::response(0x51, 0x00, frame.seq, vec![0x01]);
                    if frame.payload[1] != 0x00 {
                        self.stage = AuthStage::Failed;
                        return Err(format!(
                            "Audífonos rechazaron la autenticación (código 0x{:02X})",
                            frame.payload[1]
                        ));
                    }
                    self.stage = AuthStage::Authenticated;
                    self.peer_challenge_seq = None;
                    Ok(vec![ack])
                } else {
                    Ok(Vec::new())
                }
            }
        }
    }
}

impl Default for CommandAuth {
    fn default() -> Self {
        Self::new()
    }
}

/// Máquina de estados de autenticación mutua SPP sin encabezado (`00`/`01`/`02 pass`).
pub struct RawAuth {
    stage: AuthStage,
    expected: Option<[u8; BLOCK_LEN]>,
    buf: Vec<u8>,
}

impl RawAuth {
    pub fn new() -> Self {
        Self {
            stage: AuthStage::Idle,
            expected: None,
            buf: Vec::new(),
        }
    }

    pub fn is_authenticated(&self) -> bool {
        self.stage == AuthStage::Authenticated
    }

    pub fn start(&mut self, challenge: [u8; BLOCK_LEN]) -> Vec<u8> {
        self.expected = Some(challenge_response(&challenge));
        self.buf.clear();
        self.stage = AuthStage::WaitingAnswer;
        let mut msg = Vec::with_capacity(17);
        msg.push(0x00);
        msg.extend_from_slice(&challenge);
        msg
    }

    /// Alimenta bytes recibidos. Devuelve `(mensajes_salientes, bytes_sobrantes_post_auth)`.
    pub fn feed(&mut self, chunk: &[u8]) -> Result<(Vec<Vec<u8>>, Vec<u8>), String> {
        if self.stage == AuthStage::Authenticated {
            return Ok((Vec::new(), chunk.to_vec()));
        }
        if matches!(self.stage, AuthStage::Idle | AuthStage::Failed) {
            return Err("La sesión RawAuth no está activa".to_string());
        }

        self.buf.extend_from_slice(chunk);
        let mut outbound = Vec::new();

        loop {
            if self.buf.is_empty() {
                break;
            }
            match self.stage {
                AuthStage::WaitingAnswer => {
                    if self.buf[0] != 0x01 {
                        self.stage = AuthStage::Failed;
                        return Err(format!(
                            "Mensaje RawAuth inesperado (esperado 0x01, recibido 0x{:02X})",
                            self.buf[0]
                        ));
                    }
                    if self.buf.len() < 17 {
                        break;
                    }
                    let msg: Vec<u8> = self.buf.drain(0..17).collect();
                    let expected = self.expected.take().unwrap_or([0u8; 16]);
                    if !ct_eq(&msg[1..17], &expected) {
                        self.stage = AuthStage::Failed;
                        return Err("Respuesta SAFER+ RawAuth inválida".to_string());
                    }
                    self.stage = AuthStage::WaitingChallenge;
                    outbound.push(AUTH_PASS.to_vec());
                }
                AuthStage::WaitingChallenge => {
                    if self.buf[0] != 0x00 {
                        self.stage = AuthStage::Failed;
                        return Err(format!(
                            "Reto RawAuth inesperado (esperado 0x00, recibido 0x{:02X})",
                            self.buf[0]
                        ));
                    }
                    if self.buf.len() < 17 {
                        break;
                    }
                    let msg: Vec<u8> = self.buf.drain(0..17).collect();
                    let mut peer_challenge = [0u8; BLOCK_LEN];
                    peer_challenge.copy_from_slice(&msg[1..17]);
                    let answer = challenge_response(&peer_challenge);
                    let mut reply = Vec::with_capacity(17);
                    reply.push(0x01);
                    reply.extend_from_slice(&answer);
                    self.stage = AuthStage::WaitingResult;
                    outbound.push(reply);
                }
                AuthStage::WaitingResult => {
                    let check_len = self.buf.len().min(AUTH_PASS.len());
                    if self.buf[..check_len] != AUTH_PASS[..check_len] {
                        self.stage = AuthStage::Failed;
                        return Err("Audífonos rechazaron RawAuth".to_string());
                    }
                    if self.buf.len() < AUTH_PASS.len() {
                        break;
                    }
                    self.buf.drain(0..AUTH_PASS.len());
                    self.stage = AuthStage::Authenticated;
                    let leftover = std::mem::take(&mut self.buf);
                    return Ok((outbound, leftover));
                }
                _ => break,
            }
        }

        Ok((outbound, Vec::new()))
    }
}

impl Default for RawAuth {
    fn default() -> Self {
        Self::new()
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_and_log_tables_are_inverses() {
        let exp = exp_table();
        let log = log_table();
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
        let out1 = challenge_response(&challenge);
        let out2 = challenge_response(&challenge);
        assert_eq!(out1, out2);
        assert_ne!(out1, SEQ);
    }

    #[test]
    fn safer_plus_avalanche_on_single_bit_change() {
        let c1 = [0xAA; 16];
        let mut c2 = c1;
        c2[0] ^= 0x01;
        let o1 = challenge_response(&c1);
        let o2 = challenge_response(&c2);
        let diff_bits: u32 = o1
            .iter()
            .zip(o2.iter())
            .map(|(a, b)| (a ^ b).count_ones())
            .sum();
        assert!(
            diff_bits >= 32,
            "efecto avalancha esperado >= 32 bits, obtuvo {diff_bits}"
        );
    }

    #[test]
    fn command_auth_mutual_handshake_succeeds() {
        let mut auth = CommandAuth::new();
        let host_challenge = [0x11; 16];
        let tx0 = auth.start(host_challenge);
        assert_eq!(tx0.opcode, 0x50);
        assert_eq!(tx0.payload.len(), 17);

        // Peer answers our challenge
        let mut peer_ans = vec![0x01];
        peer_ans.extend_from_slice(&challenge_response(&host_challenge));
        let rx0 = Frame::response(0x50, 0x00, tx0.seq, peer_ans);
        let tx1 = auth.handle_frame(&rx0).unwrap();
        assert_eq!(tx1.len(), 1);
        assert_eq!(tx1[0].opcode, 0x51);
        assert_eq!(tx1[0].payload, vec![0x01, 0x00]);

        // Peer ACKs 0x51
        let ack = Frame::response(0x51, 0x00, tx1[0].seq, vec![0x01]);
        assert!(auth.handle_frame(&ack).unwrap().is_empty());

        // Peer sends its own challenge
        let peer_challenge = [0x42; 16];
        let mut peer_req = vec![0x01];
        peer_req.extend_from_slice(&peer_challenge);
        let rx1 = Frame::request(0x50, 0x07, peer_req);
        let tx2 = auth.handle_frame(&rx1).unwrap();
        assert_eq!(tx2.len(), 1);
        assert_eq!(&tx2[0].payload[1..17], &challenge_response(&peer_challenge));

        // Peer sends pass result
        let rx2 = Frame::request(0x51, 0x08, vec![0x07, 0x00]);
        let tx3 = auth.handle_frame(&rx2).unwrap();
        assert_eq!(tx3.len(), 1);
        assert_eq!(tx3[0].payload, vec![0x01]);
        assert!(auth.is_authenticated());
    }

    #[test]
    fn raw_auth_mutual_handshake_succeeds_with_fragmentation_and_leftover() {
        let mut auth = RawAuth::new();
        let host_challenge = [0x33; 16];
        let tx0 = auth.start(host_challenge);
        assert_eq!(tx0[0], 0x00);
        assert_eq!(tx0.len(), 17);

        let mut peer_ans = vec![0x01];
        peer_ans.extend_from_slice(&challenge_response(&host_challenge));
        let (out1, left1) = auth.feed(&peer_ans[..5]).unwrap();
        assert!(out1.is_empty() && left1.is_empty());
        let (out2, _) = auth.feed(&peer_ans[5..]).unwrap();
        assert_eq!(out2, vec![AUTH_PASS.to_vec()]);

        let peer_challenge = [0x77; 16];
        let mut peer_req = vec![0x00];
        peer_req.extend_from_slice(&peer_challenge);
        let (out3, _) = auth.feed(&peer_req).unwrap();
        let mut expected_reply = vec![0x01];
        expected_reply.extend_from_slice(&challenge_response(&peer_challenge));
        assert_eq!(out3, vec![expected_reply]);

        let mut final_chunk = AUTH_PASS.to_vec();
        final_chunk.extend_from_slice(&[0xFE, 0xDC, 0xBA]);
        let (_out4, leftover) = auth.feed(&final_chunk).unwrap();
        assert!(auth.is_authenticated());
        assert_eq!(leftover, vec![0xFE, 0xDC, 0xBA]);
    }
}
