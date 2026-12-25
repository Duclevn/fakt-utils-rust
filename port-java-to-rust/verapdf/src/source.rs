//! `SeekableInputStream`: bytes to jump about in, with the errors of the two ways Java keeps them.

use crate::cos::{Fault, Obj, io};
use std::rc::Rc;

type Res<T> = Result<T, Fault>;

/// From this size on Java keeps a stream in a file, where jumping past the end is a runtime exception.
pub const IN_FILE: usize = 10240;

#[derive(Clone)]
pub struct Source {
    pub data: Rc<[u8]>,
    pub pos: usize,
    in_file: bool,
}

impl Source {
    /// The decoded data of a stream in a document of that size.
    pub fn of(stream: &Obj, document: usize) -> Source {
        let data = stream.stream().map(|s| s.data()).unwrap_or_default();
        let size = if stream.known("Filter") { data.len() } else { document };
        Source { data, pos: 0, in_file: size >= IN_FILE }
    }

    pub fn byte(&mut self) -> Res<i32> {
        match self.data.get(self.pos) {
            Some(&b) => {
                self.pos += 1;
                Ok(b.into())
            }
            None => io("End of file is reached"),
        }
    }

    pub fn peek(&self) -> i32 {
        self.data.get(self.pos).map_or(-1, |&b| b.into())
    }

    pub fn short(&mut self) -> Res<i32> {
        Ok(self.byte()? << 8 | self.byte()?)
    }

    pub fn long(&mut self) -> Res<i64> {
        Ok(i64::from(self.short()?) << 16 | i64::from(self.short()?))
    }

    pub fn seek(&mut self, to: i64) -> Res<()> {
        match usize::try_from(to) {
            Ok(to) if to <= self.data.len() => {
                self.pos = to;
                Ok(())
            }
            Ok(_) if self.in_file => Err(Fault::Fatal("IllegalArgumentException: Destination offset is greater than stream length".into())),
            _ => io("Can't seek for offset"),
        }
    }

    pub fn skip(&mut self, n: usize) {
        self.pos = self.data.len().min(self.pos + n);
    }

    pub fn left(&self) -> usize {
        self.data.len() - self.pos
    }

    /// As many bytes, with zeros for those that are not there.
    pub fn take(&mut self, n: usize) -> Vec<u8> {
        let mut out = self.data[self.pos..self.data.len().min(self.pos + n)].to_vec();
        self.pos += out.len();
        out.resize(n, 0);
        out
    }

    /// `getStream(offset, length)`.
    pub fn part(&self, from: i64, length: i64) -> Res<Source> {
        let size = self.data.len() as i64;
        let bad = if self.in_file { from > size } else { from <= 0 || from >= size || from + length > size };
        if bad || from < 0 {
            return io("no such part of the stream");
        }
        let to = if length < 0 { size } else { size.min(from + length) };
        Ok(Source { data: self.data[from as usize..to.max(from) as usize].into(), pos: 0, in_file: self.in_file })
    }
}
