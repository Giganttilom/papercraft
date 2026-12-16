//! Length-delimited protobuf records. Only decode the fields needed by the importer.
use super::{INVALID, Result};

pub fn take<'a>(src: &mut &'a [u8], count: usize) -> Result<&'a [u8]> {
    let (value, rest) = src.split_at_checked(count).ok_or(INVALID)?;
    *src = rest;
    Ok(value)
}

fn varint(src: &mut &[u8]) -> Result<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let byte = take(src, 1)?[0];
        if shift == 63 && byte > 1 {
            return Err(INVALID);
        }
        value |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return Ok(value);
        }
    }
    Err(INVALID)
}

fn delimited<'a>(src: &mut &'a [u8]) -> Result<&'a [u8]> {
    let n = usize::try_from(varint(src)?).map_err(|_| INVALID)?;
    take(src, n)
}

pub fn records<'a>(
    mut src: &'a [u8],
    mut visit: impl FnMut(&Message<'a>) -> Result<()>,
) -> Result<()> {
    while !src.is_empty() {
        visit(&Message::parse(delimited(&mut src)?)?)?;
    }
    Ok(())
}

pub struct Message<'a>(Vec<(u64, &'a [u8], u64)>);
impl<'a> Message<'a> {
    pub fn parse(mut src: &'a [u8]) -> Result<Self> {
        let mut fields = Vec::new();
        while !src.is_empty() {
            let tag = varint(&mut src)?;
            if tag < 8 || fields.len() >= 4096 {
                return Err(INVALID);
            }
            let mut number = 0;
            let data = match tag & 7 {
                0 => {
                    number = varint(&mut src)?;
                    &[][..]
                }
                1 => take(&mut src, 8)?,
                2 => delimited(&mut src)?,
                5 => take(&mut src, 4)?,
                _ => return Err(INVALID),
            };
            fields.push((tag, data, number));
        }
        Ok(Self(fields))
    }
    pub fn repeated(&self, field: u64) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.0
            .iter()
            .filter(move |f| f.0 == field * 8 + 2)
            .map(|f| f.1)
    }
    pub fn bytes(&self, field: u64) -> &'a [u8] {
        self.0
            .iter()
            .find(|f| f.0 == field * 8 + 2)
            .map_or(&[], |f| f.1)
    }
    pub fn nested(&self, field: u64) -> Result<Self> {
        Self::parse(self.bytes(field))
    }
    pub fn number(&self, field: u64) -> u64 {
        self.0.iter().find(|f| f.0 == field * 8).map_or(0, |f| f.2)
    }
    pub fn float(&self, field: u64, default: f32) -> f32 {
        self.0
            .iter()
            .find(|f| f.0 == field * 8 + 5)
            .and_then(|f| f.1.try_into().ok())
            .map(f32::from_le_bytes)
            .filter(|v| v.is_finite())
            .unwrap_or(default)
    }
    pub fn text(&self, field: u64) -> Result<&'a str> {
        std::str::from_utf8(self.bytes(field)).map_err(|_| INVALID)
    }
}
