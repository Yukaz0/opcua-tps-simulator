use crate::error::{Error, Result};

pub trait Encode {
    fn encode(&self, w: &mut Encoder);
}

pub trait Decode: Sized {
    fn decode(r: &mut Decoder<'_>) -> Result<Self>;
}

#[derive(Debug, Default)]
pub struct Encoder {
    buf: Vec<u8>,
    err: Option<Error>,
}

impl Encoder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn finish(self) -> Result<Vec<u8>> {
        match self.err {
            Some(e) => Err(e),
            None => Ok(self.buf),
        }
    }

    pub fn fail(&mut self, e: Error) {
        self.err.get_or_insert(e);
    }

    pub fn put(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    pub fn write<T: Encode + ?Sized>(&mut self, v: &T) {
        v.encode(self);
    }

    pub fn write_len(&mut self, n: usize) {
        match i32::try_from(n) {
            Ok(n) => self.write(&n),
            Err(_) => self.fail(Error::TooLong(n)),
        }
    }

    pub fn write_null(&mut self) {
        self.write(&-1i32);
    }

    pub fn write_byte_string(&mut self, v: Option<&[u8]>) {
        match v {
            None => self.write_null(),
            Some(b) => {
                self.write_len(b.len());
                self.put(b);
            }
        }
    }

    pub fn write_array<T: Encode>(&mut self, items: &[T]) {
        if items.is_empty() {
            self.write_null();
            return;
        }
        self.write_len(items.len());
        for item in items {
            item.encode(self);
        }
    }
}

pub const MAX_DEPTH: u8 = 16;

#[derive(Debug)]
pub struct Decoder<'a> {
    data: &'a [u8],
    pos: usize,
    depth: u8,
}

impl<'a> Decoder<'a> {
    #[must_use]
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            depth: 0,
        }
    }

    #[must_use]
    pub fn position(&self) -> usize {
        self.pos
    }

    #[must_use]
    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    pub fn finish(&self) -> Result<()> {
        match self.remaining() {
            0 => Ok(()),
            n => Err(Error::TrailingBytes(n)),
        }
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or(Error::BufferTooShort)?;
        let s = self.data.get(self.pos..end).ok_or(Error::BufferTooShort)?;
        self.pos = end;
        Ok(s)
    }

    pub fn read<T: Decode>(&mut self) -> Result<T> {
        T::decode(self)
    }

    fn read_len(&mut self) -> Result<Option<usize>> {
        let n: i32 = self.read()?;
        if n == -1 {
            return Ok(None);
        }
        usize::try_from(n)
            .map(Some)
            .map_err(|_| Error::InvalidLength(n))
    }

    pub fn read_byte_string(&mut self) -> Result<Option<Vec<u8>>> {
        Ok(match self.read_len()? {
            None => None,
            Some(n) => Some(self.take(n)?.to_vec()),
        })
    }

    pub fn read_array<T: Decode>(&mut self) -> Result<Vec<T>> {
        self.read_array_with(T::decode)
    }

    pub fn read_array_with<T>(
        &mut self,
        mut f: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let n: i32 = self.read()?;
        if n == -1 {
            return Ok(Vec::new());
        }
        let len = usize::try_from(n).map_err(|_| Error::InvalidLength(n))?;
        if len > self.remaining() {
            return Err(Error::InvalidLength(n));
        }
        let mut v = Vec::with_capacity(len.min(1024));
        for _ in 0..len {
            v.push(f(self)?);
        }
        Ok(v)
    }

    pub(crate) fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth >= MAX_DEPTH {
            return Err(Error::TooDeep(MAX_DEPTH));
        }
        self.depth += 1;
        let out = f(self);
        self.depth -= 1;
        out
    }
}

macro_rules! number {
    ($($t:ty),*) => {$(
        impl Encode for $t {
            fn encode(&self, w: &mut Encoder) {
                w.put(&self.to_le_bytes());
            }
        }
        impl Decode for $t {
            fn decode(r: &mut Decoder<'_>) -> Result<Self> {
                let b = r.take(std::mem::size_of::<$t>())?;
                Ok(<$t>::from_le_bytes(b.try_into().map_err(|_| Error::BufferTooShort)?))
            }
        }
    )*};
}
number!(i8, u8, i16, u16, i32, u32, i64, u64, f32, f64);

impl Encode for bool {
    fn encode(&self, w: &mut Encoder) {
        w.write(&u8::from(*self));
    }
}

impl Decode for bool {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        Ok(r.read::<u8>()? != 0)
    }
}

impl Encode for str {
    fn encode(&self, w: &mut Encoder) {
        w.write_len(self.len());
        w.put(self.as_bytes());
    }
}

impl Encode for String {
    fn encode(&self, w: &mut Encoder) {
        self.as_str().encode(w);
    }
}

impl Decode for String {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        match r.read_len()? {
            None => Ok(String::new()),
            Some(n) => String::from_utf8(r.take(n)?.to_vec()).map_err(|_| Error::InvalidUtf8),
        }
    }
}
