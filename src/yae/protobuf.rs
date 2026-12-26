//! 零依赖 Protobuf wire format 只读解析器。

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WireValue<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
    Fixed64(u64),
}

pub fn read_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut result: u64 = 0;
    let mut shift = 0u32;
    while *pos < buf.len() {
        let b = buf[*pos];
        *pos += 1;
        if shift >= 64 {
            return None;
        }
        result |= u64::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            return Some(result);
        }
        shift += 7;
    }
    None
}

pub fn iter_fields(mut buf: &[u8]) -> impl Iterator<Item = (u32, WireValue<'_>)> {
    std::iter::from_fn(move || {
        if buf.is_empty() {
            return None;
        }
        let mut pos = 0usize;
        let tag = read_varint(buf, &mut pos)?;
        if tag == 0 || (tag >> 3) == 0 {
            return None;
        }
        let field_no = (tag >> 3) as u32;
        let wire = (tag & 0x07) as u8;
        match wire {
            0 => {
                let mut vpos = pos;
                let v = read_varint(buf, &mut vpos)?;
                buf = &buf[vpos..];
                Some((field_no, WireValue::Varint(v)))
            }
            1 => {
                if buf.len() < pos + 8 {
                    return None;
                }
                let v = u64::from_le_bytes(buf[pos..pos + 8].try_into().ok()?);
                buf = &buf[pos + 8..];
                Some((field_no, WireValue::Fixed64(v)))
            }
            2 => {
                let mut lpos = pos;
                let len = read_varint(buf, &mut lpos)? as usize;
                // 先检查 lpos 合法性，再用减法比较长度，避免构造极大 len 触发 usize 加法溢出
                if lpos > buf.len() || len > buf.len() - lpos {
                    return None;
                }
                let s = &buf[lpos..lpos + len];
                buf = &buf[lpos + len..];
                Some((field_no, WireValue::Bytes(s)))
            }
            5 => {
                if buf.len() < pos + 4 {
                    return None;
                }
                let v = u32::from_le_bytes(buf[pos..pos + 4].try_into().ok()?);
                buf = &buf[pos + 4..];
                Some((field_no, WireValue::Fixed32(v)))
            }
            _ => None,
        }
    })
}

/// 收集只含 Varint 的扁平字段表（若遇到非 Varint 字段返回 None，与原版的字典解析一致）。
pub fn flat_varint_map(buf: &[u8]) -> Option<Vec<(u32, u32)>> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (no, val) in iter_fields(buf) {
        if let WireValue::Varint(v) = val {
            // 与 Dictionary[field] = value 一致：重复字段以后者覆盖前者
            if let Some(entry) = out.iter_mut().find(|(k, _)| *k == no) {
                entry.1 = v as u32;
            } else {
                out.push((no, v as u32));
            }
        } else {
            return None;
        }
    }
    Some(out)
}
