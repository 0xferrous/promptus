use std::io::{self, Read, Write};

use serde::{Serialize, de::DeserializeOwned};

pub const MAX_FRAME_BYTES: usize = 1024 * 1024;

pub fn write_frame<T: Serialize>(writer: &mut impl Write, value: &T) -> io::Result<()> {
    let payload = rmp_serde::to_vec_named(value)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame exceeds maximum size",
        ));
    }
    writer.write_all(&(payload.len() as u32).to_be_bytes())?;
    writer.write_all(&payload)?;
    writer.flush()
}

pub fn read_frame<T: DeserializeOwned>(reader: &mut impl Read) -> io::Result<T> {
    let mut header = [0u8; 4];
    reader.read_exact(&mut header)?;
    let length = u32::from_be_bytes(header) as usize;
    if length == 0 || length > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid frame length",
        ));
    }
    let mut payload = vec![0u8; length];
    reader.read_exact(&mut payload)?;
    rmp_serde::from_slice(&payload)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Hello;

    #[test]
    fn round_trip() {
        let hello = Hello {
            protocol_versions: vec![1],
            catalog_ids: vec!["catalog".into()],
        };
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &hello).unwrap();
        let decoded: Hello = read_frame(&mut bytes.as_slice()).unwrap();
        assert_eq!(decoded.protocol_versions, vec![1]);
    }
}
