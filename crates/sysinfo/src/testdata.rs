//! Builders for the tests: SMBIOS tables made field by field, as firmware writes them.

/// One SMBIOS structure: its type, its formatted length (header included), the bytes to put at
/// offsets, and its strings (numbered from 1).
pub struct St {
    pub kind: u8,
    pub len: usize,
    pub at: Vec<(usize, Vec<u8>)>,
    pub strings: Vec<String>,
    pub handle: u16,
}

impl St {
    pub fn new(kind: u8, len: usize) -> St {
        St {
            kind,
            len,
            at: Vec::new(),
            strings: Vec::new(),
            handle: 0,
        }
    }

    pub fn handle(mut self, h: u16) -> St {
        self.handle = h;
        self
    }

    pub fn byte(mut self, o: usize, v: u8) -> St {
        self.at.push((o, vec![v]));
        self
    }

    pub fn word(mut self, o: usize, v: u16) -> St {
        self.at.push((o, v.to_le_bytes().to_vec()));
        self
    }

    pub fn dword(mut self, o: usize, v: u32) -> St {
        self.at.push((o, v.to_le_bytes().to_vec()));
        self
    }

    pub fn qword(mut self, o: usize, v: u64) -> St {
        self.at.push((o, v.to_le_bytes().to_vec()));
        self
    }

    pub fn bytes(mut self, o: usize, v: &[u8]) -> St {
        self.at.push((o, v.to_vec()));
        self
    }

    /// Adds a string and points the byte at `o` to it.
    pub fn string(mut self, o: usize, s: &str) -> St {
        self.strings.push(s.to_string());
        let n = self.strings.len() as u8;
        self.byte(o, n)
    }

    fn encode(&self) -> Vec<u8> {
        let mut d = vec![0u8; self.len];
        d[0] = self.kind;
        d[1] = self.len as u8;
        d[2..4].copy_from_slice(&self.handle.to_le_bytes());
        for (o, b) in &self.at {
            d[*o..*o + b.len()].copy_from_slice(b);
        }
        if self.strings.is_empty() {
            d.extend([0, 0]);
        } else {
            for s in &self.strings {
                d.extend(s.as_bytes());
                d.push(0);
            }
            d.push(0);
        }
        d
    }
}

/// `GetSystemFirmwareTable('RSMB')`'s buffer for SMBIOS `major.minor` with these structures and
/// the end record.
pub fn rsmb(major: u8, minor: u8, structures: &[St]) -> Vec<u8> {
    let mut table = Vec::new();
    for s in structures {
        table.extend(s.encode());
    }
    table.extend([127, 4, 0xFF, 0xFF, 0, 0]);
    let mut raw = vec![0, major, minor, 0];
    raw.extend((table.len() as u32).to_le_bytes());
    raw.extend(table);
    raw
}

/// A small pseudo-random generator (xorshift), so the random-bytes tests are the same every run.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}
