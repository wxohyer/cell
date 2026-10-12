#![allow(dead_code)] // Each GPU probe uses only the direction it needs.
//! Test-only wire adaptation. Historical field payloads remain 80 bytes; the
//! actual production storage stride is supplied by the caller. No oracle values.
pub const FIELD_BYTES: usize = 80;
pub fn pad_fields(fields: &[u8], stride: usize) -> Vec<u8> {
    assert!(stride >= FIELD_BYTES);
    assert_eq!(fields.len() % FIELD_BYTES, 0);
    let bytes = (fields.len() / FIELD_BYTES).checked_mul(stride).unwrap();
    let mut storage = Vec::with_capacity(bytes);
    for record in fields.chunks_exact(FIELD_BYTES) {
        storage.extend_from_slice(record);
        storage.resize(storage.len() + stride - FIELD_BYTES, 0);
    }
    storage
}
pub fn project_fields(storage: &[u8], stride: usize) -> Vec<u8> {
    assert!(stride >= FIELD_BYTES);
    assert_eq!(storage.len() % stride, 0);
    let mut fields = Vec::with_capacity(storage.len() / stride * FIELD_BYTES);
    for record in storage.chunks_exact(stride) {
        fields.extend_from_slice(&record[..FIELD_BYTES]);
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pixel_wire_projection_keeps_every_historical_bit_and_separates_tail() {
        let fields: Vec<u8> = (0..160).map(|i| (i * 71) as u8).collect();
        let mut wire = pad_fields(&fields, 96);
        assert_eq!(wire.len(), 192);
        assert_eq!(&wire[80..96], &[0; 16]);
        assert_eq!(&wire[176..192], &[0; 16]);
        // A changed compensation lane cannot alter any expected prefix field.
        wire[80..96].fill(0xa5);
        wire[176..192].fill(0x5a);
        assert_eq!(project_fields(&wire, 96), fields);
        assert_eq!(project_fields(&fields, 80), fields);
    }
}
