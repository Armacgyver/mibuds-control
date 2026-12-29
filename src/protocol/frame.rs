//! Codificación y decodificación de tramas del protocolo Xiaomi MMA / miwear.
//!
//! Formato:
//! `FE DC BA | TYPE | OPCODE | LEN_HI LEN_LO | [STATUS] | SEQ | PAYLOAD... | EF`
//!
//! Reglas:
//! - Si `(TYPE & 0x40) != 0` es solicitud/notificación sin byte `STATUS`.
//! - En caso contrario es respuesta e incluye byte `STATUS` antes de `SEQ`.
//! - `LEN` es u16 big-endian y cuenta desde el primer byte después de `LEN` hasta antes de `EF`.
//!   - Request/notify: `LEN = 1 (SEQ) + payload.len()`
//!   - Response: `LEN = 1 (STATUS) + 1 (SEQ) + payload.len()`
//! - Longitud total = `7 + LEN + 1`.

use thiserror::Error;

pub const FRAME_HEADER: [u8; 3] = [0xFE, 0xDC, 0xBA];
pub const FRAME_END: u8 = 0xEF;
pub const HEADER_SIZE: usize = 7; // 3 header + 1 type + 1 opcode + 2 len

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameType {
    /// Solicitud del host (PC/teléfono) hacia los audífonos (`0xC4`).
    PhoneRequest,
    /// Respuesta hacia el host (`0x04`).
    Response,
    /// Solicitud iniciada por los audífonos (`0xC0`).
    EarbudsRequest,
    /// Notificación espontánea de los audífonos (`0xC7`).
    EarbudsNotify,
    /// Otro valor de tipo válido según la especificación MMA.
    Raw(u8),
}

impl FrameType {
    pub fn from_byte(b: u8) -> Self {
        match b {
            0xC4 => Self::PhoneRequest,
            0x04 => Self::Response,
            0xC0 => Self::EarbudsRequest,
            0xC7 => Self::EarbudsNotify,
            other => Self::Raw(other),
        }
    }

    pub fn to_byte(self) -> u8 {
        match self {
            Self::PhoneRequest => 0xC4,
            Self::Response => 0x04,
            Self::EarbudsRequest => 0xC0,
            Self::EarbudsNotify => 0xC7,
            Self::Raw(b) => b,
        }
    }

    /// Según la especificación MMA, bit 6 (`0x40`) indica ausencia de byte `STATUS`.
    pub fn has_status(self) -> bool {
        (self.to_byte() & 0x40) == 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub frame_type: FrameType,
    pub opcode: u8,
    pub status: Option<u8>,
    pub seq: u8,
    pub payload: Vec<u8>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum FrameError {
    #[error("trama demasiado corta: {0} bytes")]
    TooShort(usize),
    #[error("cabecera inválida (se esperaba FE DC BA)")]
    InvalidHeader,
    #[error("byte final inválido: 0x{0:02X} (se esperaba 0xEF)")]
    InvalidEnd(u8),
    #[error("longitud declarada ({declared}) no coincide con los datos disponibles ({available})")]
    LengthMismatch { declared: usize, available: usize },
    #[error("cuerpo demasiado corto para el tipo de trama")]
    TruncatedBody,
    #[error("payload excede el tamaño máximo de 65533 bytes")]
    PayloadTooLarge,
}

impl Frame {
    pub fn request(opcode: u8, seq: u8, payload: Vec<u8>) -> Self {
        Self {
            frame_type: FrameType::PhoneRequest,
            opcode,
            status: None,
            seq,
            payload,
        }
    }

    pub fn response(opcode: u8, status: u8, seq: u8, payload: Vec<u8>) -> Self {
        Self {
            frame_type: FrameType::Response,
            opcode,
            status: Some(status),
            seq,
            payload,
        }
    }

    pub fn notify(opcode: u8, seq: u8, payload: Vec<u8>) -> Self {
        Self {
            frame_type: FrameType::EarbudsNotify,
            opcode,
            status: None,
            seq,
            payload,
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>, FrameError> {
        let extra = if self.frame_type.has_status() { 2 } else { 1 };
        let body_len = self.payload.len() + extra;
        if body_len > u16::MAX as usize {
            return Err(FrameError::PayloadTooLarge);
        }

        let mut buf = Vec::with_capacity(HEADER_SIZE + body_len + 1);
        buf.extend_from_slice(&FRAME_HEADER);
        buf.push(self.frame_type.to_byte());
        buf.push(self.opcode);
        buf.extend_from_slice(&(body_len as u16).to_be_bytes());
        if self.frame_type.has_status() {
            buf.push(self.status.unwrap_or(0x00));
        }
        buf.push(self.seq);
        buf.extend_from_slice(&self.payload);
        buf.push(FRAME_END);
        Ok(buf)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, FrameError> {
        if bytes.len() < HEADER_SIZE + 2 {
            return Err(FrameError::TooShort(bytes.len()));
        }
        if bytes[0..3] != FRAME_HEADER {
            return Err(FrameError::InvalidHeader);
        }

        let frame_type = FrameType::from_byte(bytes[3]);
        let opcode = bytes[4];
        let body_len = u16::from_be_bytes([bytes[5], bytes[6]]) as usize;
        let expected_total = HEADER_SIZE + body_len + 1;

        if bytes.len() != expected_total {
            return Err(FrameError::LengthMismatch {
                declared: expected_total,
                available: bytes.len(),
            });
        }
        let end = bytes[expected_total - 1];
        if end != FRAME_END {
            return Err(FrameError::InvalidEnd(end));
        }

        let body = &bytes[HEADER_SIZE..expected_total - 1];
        if frame_type.has_status() {
            if body.len() < 2 {
                return Err(FrameError::TruncatedBody);
            }
            Ok(Self {
                frame_type,
                opcode,
                status: Some(body[0]),
                seq: body[1],
                payload: body[2..].to_vec(),
            })
        } else {
            if body.is_empty() {
                return Err(FrameError::TruncatedBody);
            }
            Ok(Self {
                frame_type,
                opcode,
                status: None,
                seq: body[0],
                payload: body[1..].to_vec(),
            })
        }
    }

    pub fn to_hex(&self) -> String {
        self.encode()
            .map(|b| hex::encode_upper(b))
            .unwrap_or_default()
    }
}

/// Decodificador con buffer para reconstruir tramas BLE/RFCOMM fragmentadas o concatenadas.
#[derive(Debug, Default)]
pub struct StreamDecoder {
    buf: Vec<u8>,
}

impl StreamDecoder {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn push(&mut self, chunk: &[u8]) -> Vec<Frame> {
        self.buf.extend_from_slice(chunk);
        let mut frames = Vec::new();

        loop {
            // Buscar cabecera FE DC BA
            let Some(start) = self
                .buf
                .windows(FRAME_HEADER.len())
                .position(|w| w == FRAME_HEADER)
            else {
                // Conservar a lo sumo los últimos 2 bytes por si la cabecera quedó partida
                if self.buf.len() > 2 {
                    let keep_from = self.buf.len() - 2;
                    self.buf.drain(0..keep_from);
                }
                break;
            };

            if start > 0 {
                self.buf.drain(0..start);
            }

            if self.buf.len() < HEADER_SIZE + 2 {
                break;
            }

            let body_len = u16::from_be_bytes([self.buf[5], self.buf[6]]) as usize;
            let total = HEADER_SIZE + body_len + 1;
            if self.buf.len() < total {
                break;
            }

            match Frame::decode(&self.buf[..total]) {
                Ok(frame) => {
                    frames.push(frame);
                    self.buf.drain(0..total);
                }
                Err(_) => {
                    // Descartar primer byte para resincronizar en caso de ruido
                    self.buf.drain(0..1);
                }
            }
        }

        frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_get_device_info_request() {
        let frame = Frame::request(0x02, 0x00, vec![0xFF, 0xFF, 0xFF, 0xFF]);
        let encoded = frame.encode().unwrap();
        assert_eq!(
            encoded,
            vec![0xFE, 0xDC, 0xBA, 0xC4, 0x02, 0x00, 0x05, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xEF]
        );
        let decoded = Frame::decode(&encoded).unwrap();
        assert_eq!(decoded, frame);
    }

    #[test]
    fn decode_real_notify_fixture() {
        // Fixture real documentado de notificación AF08 (14 bytes = 7 + 6 + 1)
        let bytes = hex::decode("fedcbac7f400067104000b0000ef").unwrap();
        let frame = Frame::decode(&bytes).unwrap();
        assert_eq!(frame.frame_type, FrameType::EarbudsNotify);
        assert_eq!(frame.opcode, 0xF4);
        assert_eq!(frame.status, None);
        assert_eq!(frame.seq, 0x71);
        assert_eq!(frame.payload, vec![0x04, 0x00, 0x0B, 0x00, 0x00]);
    }

    #[test]
    fn decode_official_battery_response() {
        // Ejemplo oficial Xiaomi: 00 02 00 07 [status=00] [seq=00] 04 07 05 06 FF EF
        let bytes =
            hex::decode("fedcba00020007000004070506ffef").unwrap();
        let frame = Frame::decode(&bytes).unwrap();
        assert!(frame.frame_type.has_status());
        assert_eq!(frame.opcode, 0x02);
        assert_eq!(frame.status, Some(0x00));
        assert_eq!(frame.seq, 0x00);
        assert_eq!(frame.payload, vec![0x04, 0x07, 0x05, 0x06, 0xFF]);
    }

    #[test]
    fn stream_decoder_handles_fragmentation_and_concatenation() {
        let f1 = Frame::request(0x08, 0x01, vec![0x02, 0x04, 0x01]);
        let f2 = Frame::response(0x08, 0x00, 0x01, vec![]);
        let mut combined = vec![0x00, 0x99]; // basura previa
        combined.extend(f1.encode().unwrap());
        combined.extend(f2.encode().unwrap());

        let mut decoder = StreamDecoder::new();
        let mut got = Vec::new();
        // Alimentar de 3 bytes en 3 bytes
        for chunk in combined.chunks(3) {
            got.extend(decoder.push(chunk));
        }
        assert_eq!(got, vec![f1, f2]);
    }
}
