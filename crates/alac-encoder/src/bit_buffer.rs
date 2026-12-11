// Derived from Apple's ALAC encoder, Copyright (c) 2011 Apple Inc., licensed
// under the Apache License, Version 2.0 (see LICENSE-APACHE). Rust port
// (alac-encoder 0.3.0) Copyright (c) 2019 Linus Unnebäck. Changed for
// TaperTools: see VENDORED.md.

pub struct BitBuffer<'a> {
    pub buffer: &'a mut [u8],
    pub position: usize,
}

impl<'a> BitBuffer<'a> {
    pub fn new(buffer: &'a mut [u8]) -> BitBuffer<'a> {
        BitBuffer { buffer, position: 0 }
    }

    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    // TaperTools change: upstream read and wrote a `u32` through a raw
    // pointer, which could run past the end of the buffer. These do the same
    // with bounds checks (bytes past the end are treated as zero and never
    // written; a write that really needs them panics instead of corrupting
    // memory).
    fn load(&self, at: usize) -> u32 {
        let mut b = [0u8; 4];
        let n = self.buffer.len().saturating_sub(at).min(4);
        b[..n].copy_from_slice(&self.buffer[at..at + n]);
        u32::from_be_bytes(b)
    }

    fn store(&mut self, at: usize, value: u32, bits_needed: usize) {
        let b = value.to_be_bytes();
        let n = bits_needed.div_ceil(8).min(4);
        self.buffer[at..at + n].copy_from_slice(&b[..n]);
        let avail = self.buffer.len().saturating_sub(at).min(4);
        if avail > n {
            self.buffer[at + n..at + avail].copy_from_slice(&b[n..avail]);
        }
    }

    pub fn write_lte25(&mut self, bit_values: u32, num_bits: usize) {
        debug_assert!(num_bits > 0 && num_bits <= 25);
        debug_assert!(self.position + num_bits <= self.buffer.len() * 8);

        let at = self.position >> 3;
        let shift = 32 - (self.position & 7) - num_bits;

        let curr = self.load(at);

        let mask = ((!0u32) >> (32 - num_bits)) << shift;
        let main = ((bit_values << shift) & mask) | (curr & !mask);

        self.store(at, main, (self.position & 7) + num_bits);

        self.position += num_bits;
    }

    pub fn write(&mut self, bit_values: u32, num_bits: usize) {
        debug_assert!(num_bits > 0 && num_bits <= 32);
        debug_assert!(self.position + num_bits <= self.buffer.len() * 8);

        let at = self.position >> 3;
        let shift = 32 - ((self.position as i32) & 7) - (num_bits as i32);

        let curr = self.load(at);

        if shift < 0 {
            let mask = (!0u32) >> -shift;
            let main = (bit_values >> -shift) | (curr & !mask);
            let tail = ((bit_values << (8 + shift)) & 0xff) as u8;

            self.store(at, main, 32);
            self.buffer[at + 4] = tail;
        } else {
            let mask = ((!0u32) >> (32 - num_bits)) << shift;
            let main = ((bit_values << shift) & mask) | (curr & !mask);

            self.store(at, main, (self.position & 7) + num_bits);
        }

        self.position += num_bits;
    }

    /// Align bit buffer to next byte boundary, writing zeros if requested
    pub fn byte_align(&mut self) {
        let bit = self.position & 7;

        if bit == 0 {
            return;
        }

        self.write_lte25(0, 8 - bit);
    }

    pub fn position(&self) -> usize {
        self.position
    }

    pub fn set_position(&mut self, position: usize) {
        self.position = position;
    }
}
