//! Minimal JSON object writer into a fixed buffer.
//!
//! Writes one flat-or-nested object per line. If the buffer is too small, the
//! writer records `overflow` and `finish` returns `None`: the caller drops the
//! record and counts it (FR-OBS-4). Strings are escaped.

pub struct JsonWriter<'a> {
    buf: &'a mut [u8],
    len: usize,
    overflow: bool,
    /// Whether the next field in the current object needs a leading comma.
    need_comma: bool,
}

impl<'a> JsonWriter<'a> {
    /// Start an object: writes `{`.
    pub fn new(buf: &'a mut [u8]) -> Self {
        let mut w = JsonWriter { buf, len: 0, overflow: false, need_comma: false };
        w.raw(b"{");
        w
    }

    fn raw(&mut self, s: &[u8]) {
        if self.overflow {
            return;
        }
        let end = self.len + s.len();
        if end > self.buf.len() {
            self.overflow = true;
            return;
        }
        self.buf[self.len..end].copy_from_slice(s);
        self.len = end;
    }

    fn string(&mut self, s: &str) {
        self.raw(b"\"");
        for &b in s.as_bytes() {
            match b {
                b'"' => self.raw(b"\\\""),
                b'\\' => self.raw(b"\\\\"),
                b'\n' => self.raw(b"\\n"),
                b'\r' => self.raw(b"\\r"),
                b'\t' => self.raw(b"\\t"),
                0..=0x1f => {
                    const HEX: &[u8; 16] = b"0123456789abcdef";
                    self.raw(&[b'\\', b'u', b'0', b'0', HEX[(b >> 4) as usize], HEX[(b & 0xf) as usize]]);
                }
                _ => self.raw(&[b]),
            }
        }
        self.raw(b"\"");
    }

    fn key(&mut self, k: &str) {
        if self.need_comma {
            self.raw(b",");
        }
        self.need_comma = true;
        self.string(k);
        self.raw(b":");
    }

    fn uint(&mut self, v: u64) {
        let mut tmp = [0u8; 20];
        let mut i = tmp.len();
        let mut v = v;
        loop {
            i -= 1;
            tmp[i] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        self.raw(&tmp[i..]);
    }

    pub fn str(&mut self, k: &str, v: &str) -> &mut Self {
        self.key(k);
        self.string(v);
        self
    }

    pub fn u64(&mut self, k: &str, v: u64) -> &mut Self {
        self.key(k);
        self.uint(v);
        self
    }

    pub fn i64(&mut self, k: &str, v: i64) -> &mut Self {
        self.key(k);
        if v < 0 {
            self.raw(b"-");
        }
        self.uint(v.unsigned_abs());
        self
    }

    pub fn bool(&mut self, k: &str, v: bool) -> &mut Self {
        self.key(k);
        self.raw(if v { b"true" } else { b"false" });
        self
    }

    pub fn null(&mut self, k: &str) -> &mut Self {
        self.key(k);
        self.raw(b"null");
        self
    }

    /// Lowercase hex string, e.g. for a CRC or an address.
    pub fn hex(&mut self, k: &str, v: u32) -> &mut Self {
        self.key(k);
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut s = [b'"'; 10];
        let mut i = 0;
        while i < 8 {
            s[1 + i] = HEX[((v >> (28 - 4 * i)) & 0xf) as usize];
            i += 1;
        }
        self.raw(&s);
        self
    }

    /// Begin a nested object under `k`.
    pub fn begin_obj(&mut self, k: &str) -> &mut Self {
        self.key(k);
        self.raw(b"{");
        self.need_comma = false;
        self
    }

    pub fn end_obj(&mut self) -> &mut Self {
        self.raw(b"}");
        self.need_comma = true;
        self
    }

    /// Begin an array of strings under `k`; add items with `item_str`.
    pub fn begin_arr(&mut self, k: &str) -> &mut Self {
        self.key(k);
        self.raw(b"[");
        self.need_comma = false;
        self
    }

    pub fn item_str(&mut self, v: &str) -> &mut Self {
        if self.need_comma {
            self.raw(b",");
        }
        self.need_comma = true;
        self.string(v);
        self
    }

    pub fn end_arr(&mut self) -> &mut Self {
        self.raw(b"]");
        self.need_comma = true;
        self
    }

    /// Close the object and append `\n`. Returns the encoded line, or `None`
    /// if it did not fit.
    pub fn finish(mut self) -> Option<&'a [u8]> {
        self.raw(b"}\n");
        if self.overflow {
            None
        } else {
            let JsonWriter { buf, len, .. } = self;
            Some(&buf[..len])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object() {
        let mut buf = [0u8; 128];
        let mut w = JsonWriter::new(&mut buf);
        w.str("t", "resp").bool("ok", true).u64("n", 42).i64("d", -7).hex("crc", 0xCBF43926);
        w.begin_obj("o").str("q", "a\"b\n").end_obj();
        w.begin_arr("a").item_str("x").item_str("y").end_arr();
        let line = w.finish().unwrap();
        assert_eq!(
            core::str::from_utf8(line).unwrap(),
            "{\"t\":\"resp\",\"ok\":true,\"n\":42,\"d\":-7,\"crc\":\"cbf43926\",\"o\":{\"q\":\"a\\\"b\\n\"},\"a\":[\"x\",\"y\"]}\n"
        );
    }

    #[test]
    fn overflow_is_reported() {
        let mut buf = [0u8; 8];
        let mut w = JsonWriter::new(&mut buf);
        w.str("toolong", "value");
        assert!(w.finish().is_none());
    }

    #[test]
    fn extremes() {
        let mut buf = [0u8; 128];
        let mut w = JsonWriter::new(&mut buf);
        w.u64("a", u64::MAX).i64("b", i64::MIN).u64("z", 0);
        let line = w.finish().unwrap();
        assert_eq!(
            core::str::from_utf8(line).unwrap(),
            "{\"a\":18446744073709551615,\"b\":-9223372036854775808,\"z\":0}\n"
        );
    }
}
